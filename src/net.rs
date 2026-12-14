//! Multiplayer rooms (see docs/multiplayer.md). Every game simulates its own car and sends
//! snapshots of it ~20 times a second. A Cloudflare Worker (server/) gives each room a Durable
//! Object that relays those over WebSockets to everyone else in the room. Other cars are drawn a
//! little in the past, smoothly interpolated between the snapshots either side, so network jitter
//! does not show.
//!
//! Single player runs a [`Session`] with the [`Offline`] transport; a room uses
//! [`crate::ws::WsTransport`].
use std::collections::{HashMap, VecDeque};

use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};

use crate::common::{Input, VehicleState};

/// Bumped whenever a message changes shape. Server and client refuse to talk across versions.
pub const PROTOCOL: u16 = 2;
/// Snapshots per second each car sends.
pub const SEND_HZ: f32 = 20.0;
/// How far in the past other cars are drawn, so there is a snapshot on each side to blend between.
pub const INTERP_DELAY: f32 = 0.12;
/// Most other cars drawn at once.
pub const MAX_REMOTE: usize = 15;

pub type PlayerId = u32;
/// Who the control panel's messages come from: the server never gives a player this id.
pub const HOST: PlayerId = 0;
/// The most money one gift from the panel can carry (the server allows the same).
pub const MAX_GIFT: u32 = 10_000_000;

/// Everything needed to draw someone else's car: small enough to send 20 times a second.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CarSnapshot {
    /// sender's clock, seconds since it joined the room
    pub t: f32,
    pub pos: [f32; 3],
    /// body -> world, x y z w
    pub rot: [f32; 4],
    pub vel: [f32; 3],
    /// front wheel angle, radians
    pub steer: f32,
    /// wheel rotation about the axle, radians (wrapped)
    pub spin: f32,
    pub rpm: f32,
    pub gear: i8,
    /// bit 0 brake lights, bit 1 headlights, bit 2 handbrake
    pub flags: u8,
}

impl CarSnapshot {
    pub fn from_state(t: f32, s: &VehicleState, headlights: bool) -> Self {
        let w = &s.wheels;
        let flags = (s.brake > 0.1) as u8 | (headlights as u8) << 1 | ((s.handbrake > 0.1) as u8) << 2;
        CarSnapshot {
            t,
            pos: s.pos.to_array(),
            rot: s.rot.to_array(),
            vel: s.vel.to_array(),
            steer: (w[0].steer_angle + w[1].steer_angle) * 0.5,
            spin: (w[2].spin_angle + w[3].spin_angle) * 0.5 % std::f32::consts::TAU,
            rpm: s.rpm,
            gear: s.gear.clamp(-1, 9) as i8,
            flags,
        }
    }

    pub fn from_pose(t: f32, pos: Vec3, rot: Quat) -> Self {
        CarSnapshot { t, pos: pos.to_array(), rot: rot.to_array(), ..Default::default() }
    }

    pub fn pose(&self) -> (Vec3, Quat) {
        (Vec3::from_array(self.pos), Quat::from_array(self.rot).normalize())
    }

    /// Blend towards `b` by `f` (0..1). Position follows the velocities at each end, so a car
    /// cornering between two snapshots follows the curve rather than cutting across it.
    pub fn lerp(&self, b: &CarSnapshot, f: f32) -> CarSnapshot {
        let dt = (b.t - self.t).max(1e-3);
        let (p0, p1) = (Vec3::from_array(self.pos), Vec3::from_array(b.pos));
        let (v0, v1) = (Vec3::from_array(self.vel) * dt, Vec3::from_array(b.vel) * dt);
        // cubic Hermite
        let (f2, f3) = (f * f, f * f * f);
        let pos = p0 * (2.0 * f3 - 3.0 * f2 + 1.0) + v0 * (f3 - 2.0 * f2 + f) + p1 * (-2.0 * f3 + 3.0 * f2) + v1 * (f3 - f2);
        let mix = |a: f32, b: f32| a + (b - a) * f;
        CarSnapshot {
            t: mix(self.t, b.t),
            pos: pos.to_array(),
            rot: Quat::from_array(self.rot).normalize().slerp(Quat::from_array(b.rot).normalize(), f).to_array(),
            vel: Vec3::from_array(self.vel).lerp(Vec3::from_array(b.vel), f).to_array(),
            steer: mix(self.steer, b.steer),
            spin: b.spin,
            rpm: mix(self.rpm, b.rpm),
            gear: if f < 0.5 { self.gear } else { b.gear },
            flags: if f < 0.5 { self.flags } else { b.flags },
        }
    }
}

/// One tick of driver input, packed small. Sent instead of snapshots if the game ever needs
/// replays or server-side checks; today it is the replay format's building block.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct InputFrame {
    pub tick: u32,
    pub throttle: u8,
    pub brake: u8,
    pub steer: i8,
    pub handbrake: u8,
    /// bit 0 shift up, bit 1 shift down
    pub buttons: u8,
}

impl InputFrame {
    pub fn pack(tick: u32, i: &Input) -> Self {
        let q = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        InputFrame { tick, throttle: q(i.throttle), brake: q(i.brake), steer: (i.steer.clamp(-1.0, 1.0) * 127.0).round() as i8, handbrake: q(i.handbrake), buttons: i.shift_up as u8 | (i.shift_down as u8) << 1 }
    }

    pub fn unpack(&self) -> Input {
        Input {
            throttle: self.throttle as f32 / 255.0,
            brake: self.brake as f32 / 255.0,
            steer: self.steer as f32 / 127.0,
            handbrake: self.handbrake as f32 / 255.0,
            shift_up: self.buttons & 1 != 0,
            shift_down: self.buttons & 2 != 0,
        }
    }
}

/// Who is driving what.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PlayerInfo {
    pub name: String,
    /// car file name, e.g. "rally"
    pub car: String,
    /// index into the paint list
    pub paint: u8,
}

/// Everything that crosses the wire, as JSON with a "type" tag so the Worker (TypeScript) can
/// read it without a Rust decoder.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Msg {
    /// client -> server, first message after connecting
    Hello { protocol: u16, room: String, stage: String, player: PlayerInfo },
    /// server -> client: you are in, this is the room's code and the stage it drives
    Welcome {
        protocol: u16,
        id: PlayerId,
        #[serde(default)]
        room: String,
        #[serde(default)]
        stage: String,
    },
    /// server -> client: you are not (wrong protocol, room full, ...)
    Refused { reason: String },
    /// server -> clients: someone joined (also sent once for each player already there)
    Joined { id: PlayerId, player: PlayerInfo },
    Left { id: PlayerId },
    /// client -> server: my car; server -> clients: their car (id filled in by the server)
    Snap { id: PlayerId, snap: CarSnapshot },
    /// a finished lap, for the room's results and later the leaderboard
    Lap { id: PlayerId, time: f32 },
    /// client -> server: let's all drive this stage; server -> clients: `id` picked it
    Stage { id: PlayerId, stage: String },
    /// `id` crashed into `to` and worked out the crash: `to`'s car changes velocity by `dv`.
    /// The server passes it to `to` only. Games that don't know it just ignore it.
    Bump { id: PlayerId, to: PlayerId, dv: [f32; 3] },
    /// `id` set off the Doomsday's warhead at `pos` (ground zero), heading `fwd`. The server passes
    /// it to everyone else in the room. Games (and servers) that don't know it just ignore it.
    Nuke { id: PlayerId, pos: [f32; 3], fwd: [f32; 3] },
    /// server -> client, from the host's control panel (the web page at /panel): money for your
    /// bank. Only the panel can send it; the server never passes one on from a game.
    Gift { amount: u32 },
    /// server -> clients, from the control panel: a line to show on everyone's screen
    Notice { text: String },
}

impl Msg {
    pub fn encode(&self) -> String {
        serde_json::to_string(self).expect("messages always serialize")
    }

    pub fn decode(s: &str) -> Option<Msg> {
        serde_json::from_str(s).ok()
    }
}

/// How messages get to the room: a WebSocket to the Worker, or nowhere at all.
pub trait Transport {
    fn send(&mut self, msg: &Msg);
    /// Messages that arrived since the last call.
    fn poll(&mut self) -> Vec<Msg>;
    fn connected(&self) -> bool;
    /// Why the connection ended (or never started), once it has.
    fn closed(&self) -> Option<String> {
        None
    }
}

/// Single player: sends go nowhere and nothing ever arrives.
pub struct Offline;

impl Transport for Offline {
    fn send(&mut self, _: &Msg) {}
    fn poll(&mut self) -> Vec<Msg> { Vec::new() }
    fn connected(&self) -> bool { false }
}

/// A fake room for tests: plays the server's part, echoing our own snapshots back as another
/// player after the messages make a round trip through JSON.
#[cfg(test)]
pub struct Loopback {
    pub inbox: Vec<Msg>,
    pub echo_as: PlayerId,
}

#[cfg(test)]
impl Transport for Loopback {
    fn send(&mut self, msg: &Msg) {
        let msg = Msg::decode(&msg.encode()).expect("round trip");
        match msg {
            Msg::Hello { player, .. } => {
                self.inbox.push(Msg::Welcome { protocol: PROTOCOL, id: 1, room: "ABCDE".into(), stage: "stage1".into() });
                self.inbox.push(Msg::Joined { id: self.echo_as, player });
            }
            Msg::Snap { snap, .. } => self.inbox.push(Msg::Snap { id: self.echo_as, snap }),
            other => self.inbox.push(other),
        }
    }
    fn poll(&mut self) -> Vec<Msg> { std::mem::take(&mut self.inbox) }
    fn connected(&self) -> bool { true }
}

/// Someone else's car: the snapshots heard so far and how to draw it between them.
pub struct RemoteCar {
    pub info: PlayerInfo,
    snaps: VecDeque<CarSnapshot>,
    /// their clock minus ours, smoothed
    offset: Option<f32>,
    pub best_lap: Option<f32>,
}

impl RemoteCar {
    pub fn new(info: PlayerInfo) -> Self {
        RemoteCar { info, snaps: VecDeque::new(), offset: None, best_lap: None }
    }

    /// Store a snapshot that arrived at our time `now`.
    pub fn push(&mut self, snap: CarSnapshot, now: f32) {
        // keep them in order and drop repeats; late ones are useless
        if self.snaps.back().is_some_and(|b| snap.t <= b.t) {
            return;
        }
        let off = snap.t - now;
        // follow the clock offset slowly, but jump to it if it is way off (a reconnect)
        self.offset = Some(match self.offset {
            Some(o) if (o - off).abs() < 1.0 => o + (off - o).min(0.0) + (off - o).max(0.0) * 0.05,
            _ => off,
        });
        self.snaps.push_back(snap);
        while self.snaps.len() > 32 {
            self.snaps.pop_front();
        }
    }

    /// Where to draw the car at our time `now`.
    pub fn sample(&self, now: f32) -> Option<CarSnapshot> {
        self.sample_behind(now, INTERP_DELAY)
    }

    /// Where the car is `delay` seconds before our time `now`. With no delay it is carried on
    /// from the newest snapshot along its velocity: less smooth, but where it really is, which
    /// is what matters when cars touch.
    pub fn sample_behind(&self, now: f32, delay: f32) -> Option<CarSnapshot> {
        let t = now + self.offset? - delay;
        let first = self.snaps.front()?;
        if t <= first.t {
            return Some(*first);
        }
        for (a, b) in self.snaps.iter().zip(self.snaps.iter().skip(1)) {
            if t <= b.t {
                return Some(a.lerp(b, (t - a.t) / (b.t - a.t).max(1e-4)));
            }
        }
        // ran out: carry on along the last velocity for a moment, then stop
        let last = *self.snaps.back()?;
        let ahead = (t - last.t).min(0.3);
        Some(CarSnapshot { pos: (Vec3::from_array(last.pos) + Vec3::from_array(last.vel) * ahead).to_array(), ..last })
    }
}

/// Something the player should hear about.
#[derive(Clone, Debug, PartialEq)]
pub enum NetEvent {
    /// we are in `room`, which drives `stage`
    Entered { room: String, stage: String },
    Joined(String),
    Left(String),
    Lap(String, f32),
    /// someone (named) picked another stage for the room
    Stage { by: String, stage: String },
    /// the room is gone: refused, connection lost or never made
    Closed(String),
    /// player `from` crashed into us: our car changes velocity by the vector
    Bumped(PlayerId, Vec3),
    /// player `by` (named) set off a nuke at this spot, heading this way
    Nuke { by: PlayerId, name: String, pos: Vec3, fwd: Vec3 },
    /// the host sent us money from the control panel
    Gift(u32),
    /// the host says something from the control panel
    Notice(String),
}

/// The game's side of multiplayer: who is in the room and where their cars are.
pub struct Session {
    transport: Box<dyn Transport>,
    pub me: Option<PlayerId>,
    pub remotes: HashMap<PlayerId, RemoteCar>,
    /// the room's code, once we are in
    pub room: Option<String>,
    /// our clock, seconds
    clock: f32,
    send_acc: f32,
    pub refused: Option<String>,
    events: Vec<NetEvent>,
    /// the transport was asked to connect (so going quiet means it was lost)
    live: bool,
    /// our clock when we got in
    entered: f32,
}

impl Session {
    pub fn offline() -> Self {
        Self::new(Box::new(Offline))
    }

    pub fn new(transport: Box<dyn Transport>) -> Self {
        Session { transport, me: None, remotes: HashMap::new(), room: None, clock: 0.0, send_acc: 0.0, refused: None, events: Vec::new(), live: false, entered: 0.0 }
    }

    /// In a room, or on the way into one.
    pub fn active(&self) -> bool {
        self.live && self.refused.is_none()
    }

    /// In a room right now.
    pub fn in_room(&self) -> bool {
        self.active() && self.me.is_some() && self.online()
    }

    /// What happened since the last call.
    pub fn take_events(&mut self) -> Vec<NetEvent> {
        std::mem::take(&mut self.events)
    }

    /// Tell the room our warhead just went off.
    pub fn nuke(&mut self, pos: Vec3, fwd: Vec3) {
        if let (true, Some(id)) = (self.in_room(), self.me) {
            self.transport.send(&Msg::Nuke { id, pos: pos.to_array(), fwd: fwd.to_array() });
        }
    }

    /// Tell player `to` that we crashed into them and how hard their car is shoved.
    pub fn bump(&mut self, to: PlayerId, dv: Vec3) {
        if let (true, Some(id)) = (self.in_room(), self.me) {
            self.transport.send(&Msg::Bump { id, to, dv: dv.to_array() });
        }
    }

    /// Ask the room to drive another stage.
    pub fn pick_stage(&mut self, stage: &str) {
        if let (true, Some(id)) = (self.in_room(), self.me) {
            self.transport.send(&Msg::Stage { id, stage: stage.into() });
        }
    }

    fn name_of(&self, id: PlayerId) -> String {
        // id 0 is the host's control panel
        if id == HOST {
            return "The host".into();
        }
        self.remotes.get(&id).map_or_else(|| "Someone".into(), |r| r.info.name.clone())
    }

    fn close(&mut self, reason: String) {
        if self.refused.is_none() {
            self.events.push(NetEvent::Closed(reason.clone()));
            self.refused = Some(reason);
            self.remotes.clear();
        }
    }

    pub fn online(&self) -> bool {
        self.transport.connected()
    }

    /// Ask to join `room` on `stage`.
    pub fn join(&mut self, room: &str, stage: &str, player: PlayerInfo) {
        self.live = true;
        self.transport.send(&Msg::Hello { protocol: PROTOCOL, room: room.into(), stage: stage.into(), player });
    }

    pub fn finished_lap(&mut self, time: f32) {
        if let Some(id) = self.me {
            self.transport.send(&Msg::Lap { id, time });
        }
    }

    /// Advance the clock, send our car when it is due and take in what arrived.
    pub fn tick(&mut self, dt: f32, me: &VehicleState, headlights: bool) {
        self.clock += dt;
        if self.online() && self.me.is_some() {
            self.send_acc += dt;
            if self.send_acc >= 1.0 / SEND_HZ {
                self.send_acc %= 1.0 / SEND_HZ;
                let snap = CarSnapshot::from_state(self.clock, me, headlights);
                self.transport.send(&Msg::Snap { id: self.me.unwrap_or(0), snap });
            }
        }
        for msg in self.transport.poll() {
            if self.refused.is_some() {
                break;
            }
            match msg {
                Msg::Welcome { protocol, id, room, stage } if protocol == PROTOCOL => {
                    self.me = Some(id);
                    self.entered = self.clock;
                    self.room = Some(room.clone());
                    self.events.push(NetEvent::Entered { room, stage });
                }
                Msg::Welcome { protocol, .. } => self.close(format!("The server is on a different version of the game ({protocol}, yours {PROTOCOL}). Update the game.")),
                Msg::Refused { reason } => self.close(reason),
                Msg::Joined { id, player } if Some(id) != self.me && self.remotes.len() < MAX_REMOTE => {
                    // players already in the room are announced as we arrive: only newcomers get a message
                    if self.me.is_some() && self.clock - self.entered > 0.5 {
                        self.events.push(NetEvent::Joined(player.name.clone()));
                    }
                    self.remotes.entry(id).or_insert_with(|| RemoteCar::new(player));
                }
                Msg::Left { id } => {
                    if let Some(r) = self.remotes.remove(&id) {
                        self.events.push(NetEvent::Left(r.info.name));
                    }
                }
                Msg::Bump { id, to, dv } if Some(to) == self.me && self.remotes.contains_key(&id) => {
                    let dv = Vec3::from_array(dv);
                    if dv.is_finite() {
                        self.events.push(NetEvent::Bumped(id, dv));
                    }
                }
                Msg::Nuke { id, pos, fwd } if Some(id) != self.me && self.remotes.contains_key(&id) => {
                    let (pos, fwd) = (Vec3::from_array(pos), Vec3::from_array(fwd));
                    if pos.is_finite() && fwd.is_finite() {
                        let name = self.name_of(id);
                        self.events.push(NetEvent::Nuke { by: id, name, pos, fwd });
                    }
                }
                Msg::Stage { id, stage } => {
                    let by = if Some(id) == self.me { "You".into() } else { self.name_of(id) };
                    self.events.push(NetEvent::Stage { by, stage });
                }
                Msg::Gift { amount } if self.me.is_some() && amount > 0 => self.events.push(NetEvent::Gift(amount.min(MAX_GIFT))),
                Msg::Notice { text } if self.me.is_some() => {
                    let text: String = text.chars().filter(|c| !c.is_control()).take(60).collect();
                    if !text.trim().is_empty() {
                        self.events.push(NetEvent::Notice(text));
                    }
                }
                Msg::Snap { id, snap } if Some(id) != self.me => {
                    if let Some(r) = self.remotes.get_mut(&id) {
                        r.push(snap, self.clock);
                    }
                }
                Msg::Lap { id, time } => {
                    if let Some(r) = self.remotes.get_mut(&id) {
                        r.best_lap = Some(r.best_lap.map_or(time, |b| b.min(time)));
                        let name = r.info.name.clone();
                        self.events.push(NetEvent::Lap(name, time));
                    }
                }
                _ => {}
            }
        }
        if self.live && self.refused.is_none() {
            if let Some(why) = self.transport.closed() {
                self.close(why);
            }
        }
    }

    /// Where every other car really is now, for crashing into: (player, snapshot).
    pub fn bodies(&self) -> Vec<(PlayerId, &PlayerInfo, CarSnapshot)> {
        self.remotes.iter().filter_map(|(id, r)| Some((*id, &r.info, r.sample_behind(self.clock, 0.0)?))).collect()
    }

    /// Where to draw every other car right now.
    pub fn cars(&self) -> Vec<CarSnapshot> {
        self.remotes.values().filter_map(|r| r.sample(self.clock)).collect()
    }

    /// Every other player and where to draw their car right now (None until they have sent one).
    /// Cars near `me` are drawn where they really are now rather than smoothly in the past, so a
    /// crash looks like the cars touched.
    pub fn players(&self, me: Vec3) -> Vec<(PlayerId, &RemoteCar, Option<CarSnapshot>)> {
        let mut v: Vec<_> = self
            .remotes
            .iter()
            .map(|(id, r)| {
                let far = r.sample(self.clock);
                let near = far.and_then(|f| {
                    let d = Vec3::from_array(f.pos).distance(me);
                    let k = ((d - 10.0) / 20.0).clamp(0.0, 1.0);
                    r.sample_behind(self.clock, INTERP_DELAY * k * k * (3.0 - 2.0 * k))
                });
                (*id, r, near.or(far))
            })
            .collect();
        v.sort_by_key(|p| p.0);
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_survive_json_and_name_their_type() {
        let snap = CarSnapshot { t: 1.5, pos: [1.0, 2.0, 3.0], rot: [0.0, 0.0, 0.0, 1.0], vel: [4.0, 0.0, 0.0], steer: 0.1, spin: 2.0, rpm: 5000.0, gear: 3, flags: 1 };
        for m in [
            Msg::Hello { protocol: PROTOCOL, room: "abc".into(), stage: "stage1".into(), player: PlayerInfo { name: "Me".into(), car: "rally".into(), paint: 2 } },
            Msg::Snap { id: 7, snap },
            Msg::Lap { id: 7, time: 123.4 },
            Msg::Left { id: 7 },
        ] {
            let s = m.encode();
            assert_eq!(Msg::decode(&s), Some(m), "{s}");
        }
        assert!(Msg::Snap { id: 7, snap }.encode().starts_with(r#"{"type":"snap""#));
        assert_eq!(Msg::decode(r#"{"type":"nonsense"}"#), None);
    }

    /// Exactly what the Worker in server/ sent in a local test run.
    #[test]
    fn decodes_what_the_worker_sends() {
        assert_eq!(Msg::decode(r#"{"type":"welcome","protocol":2,"id":1,"room":"K7QXM","stage":"forest"}"#), Some(Msg::Welcome { protocol: 2, id: 1, room: "K7QXM".into(), stage: "forest".into() }));
        assert_eq!(Msg::decode(r#"{"type":"stage","id":3,"stage":"snow"}"#), Some(Msg::Stage { id: 3, stage: "snow".into() }));
        assert_eq!(Msg::decode(r#"{"type":"bump","id":3,"to":1,"dv":[0,0,-4.5]}"#), Some(Msg::Bump { id: 3, to: 1, dv: [0.0, 0.0, -4.5] }));
        assert!(matches!(Msg::decode(r#"{"type":"joined","id":2,"player":{"name":"B","car":"rally","paint":1}}"#), Some(Msg::Joined { id: 2, .. })));
        let snap = Msg::decode(r#"{"type":"snap","id":1,"snap":{"t":1,"pos":[1,2,3],"rot":[0,0,0,1],"vel":[0,0,0],"steer":0,"spin":0,"rpm":3000,"gear":2,"flags":0}}"#);
        assert!(matches!(snap, Some(Msg::Snap { id: 1, snap }) if snap.pos == [1.0, 2.0, 3.0] && snap.gear == 2));
        assert_eq!(Msg::decode(r#"{"type":"left","id":1}"#), Some(Msg::Left { id: 1 }));
        assert!(matches!(Msg::decode(r#"{"type":"refused","reason":"room is full"}"#), Some(Msg::Refused { .. })));
        // from the control panel
        assert_eq!(Msg::decode(r#"{"type":"gift","amount":50000}"#), Some(Msg::Gift { amount: 50000 }));
        assert_eq!(Msg::decode(r#"{"type":"notice","text":"next race in 5"}"#), Some(Msg::Notice { text: "next race in 5".into() }));
    }

    /// What the host does from the control panel reaches the game as something to show.
    #[test]
    fn the_control_panel_reaches_the_game() {
        let mut s = Session::new(Box::new(Loopback { inbox: Vec::new(), echo_as: 9 }));
        let me = VehicleState::default();
        // nothing counts before we are in a room
        s.transport.send(&Msg::Gift { amount: 5 });
        s.tick(0.1, &me, false);
        assert!(!s.take_events().iter().any(|e| matches!(e, NetEvent::Gift(_))));
        s.join("room", "stage1", PlayerInfo { name: "Me".into(), car: "rally".into(), paint: 0 });
        s.tick(0.1, &me, false);
        s.take_events();
        s.transport.send(&Msg::Gift { amount: 50_000 });
        s.transport.send(&Msg::Gift { amount: u32::MAX });
        s.transport.send(&Msg::Notice { text: "race at 9\nok".into() });
        s.transport.send(&Msg::Stage { id: HOST, stage: "coast".into() });
        s.tick(0.1, &me, false);
        let ev = s.take_events();
        assert!(ev.contains(&NetEvent::Gift(50_000)), "{ev:?}");
        assert!(ev.contains(&NetEvent::Gift(MAX_GIFT)), "a gift is capped: {ev:?}");
        assert!(ev.contains(&NetEvent::Notice("race at 9ok".into())), "{ev:?}");
        assert!(ev.contains(&NetEvent::Stage { by: "The host".into(), stage: "coast".into() }), "{ev:?}");
    }

    /// The panel's map picker (server/src/stages.ts) lists every stage, with the game's names.
    #[test]
    fn panel_knows_every_stage() {
        let ts = include_str!("../server/src/stages.ts");
        for s in crate::stages::STAGES {
            assert!(ts.contains(&format!(r#"{{ id: "{}", name: "{}" }}"#, s.id, s.name)), "add {} to server/src/stages.ts", s.id);
            assert!(ts.contains(&format!(r#"../../assets/stages/{}_1.jpg"#, s.id)), "add {}'s picture to server/src/stages.ts", s.id);
        }
    }

    #[test]
    fn input_frames_pack_tightly() {
        let i = Input { throttle: 0.5, brake: 0.0, steer: -0.75, handbrake: 1.0, shift_up: true, shift_down: false };
        let back = InputFrame::pack(42, &i).unpack();
        assert!((back.throttle - 0.5).abs() < 0.01 && (back.steer + 0.75).abs() < 0.01 && back.handbrake == 1.0 && back.shift_up && !back.shift_down);
    }

    /// A car driving a circle, heard through a jittery connection, is drawn smoothly on its path.
    #[test]
    fn remote_cars_are_drawn_smoothly_between_snapshots() {
        let mut s = Session::new(Box::new(Loopback { inbox: Vec::new(), echo_as: 9 }));
        s.join("room", "stage1", PlayerInfo { name: "Me".into(), car: "rally".into(), paint: 0 });
        let (r, w) = (30.0f32, 0.5f32); // 15 m/s round a 30 m circle
        let state = |t: f32| VehicleState {
            pos: Vec3::new(r * (w * t).cos(), 0.0, r * (w * t).sin()),
            vel: Vec3::new(-r * w * (w * t).sin(), 0.0, r * w * (w * t).cos()),
            rot: Quat::from_rotation_y(-w * t),
            ..Default::default()
        };
        let dt = 1.0 / 60.0;
        let mut worst = 0.0f32;
        let mut last: Option<Vec3> = None;
        let mut biggest_step = 0.0f32;
        for i in 0..600 {
            let t = i as f32 * dt;
            s.tick(dt, &state(t), false);
            assert_eq!(s.me, Some(1));
            if let Some(c) = s.cars().first() {
                let p = Vec3::from_array(c.pos);
                // on the circle, even between snapshots
                worst = worst.max((p.length() - r).abs());
                if let Some(l) = last {
                    biggest_step = biggest_step.max(l.distance(p));
                }
                last = Some(p);
            }
        }
        println!("off the circle by {worst:.3} m at most, biggest step per frame {biggest_step:.3} m");
        assert!(last.is_some(), "never saw the other car");
        assert!(worst < 0.05, "cuts corners: {worst}");
        assert!(biggest_step < 15.0 * dt * 1.6, "jerky: {biggest_step}");
    }

    #[test]
    fn offline_session_is_quiet() {
        let mut s = Session::offline();
        s.tick(0.1, &VehicleState::default(), false);
        assert!(!s.online() && s.cars().is_empty() && s.me.is_none());
    }
}
