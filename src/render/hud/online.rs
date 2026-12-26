//! The multiplayer screen: create a room or type a friend's code on one page, and the room's
//! lobby (its code, who is in it, and Drive).
use super::*;

const CODE_LEN: usize = 5;
const RED: Col = [1.0, 0.36, 0.30, 1.0];
const PANEL_TOP: Col = [0.07, 0.08, 0.11, 0.86];
const PANEL_BOT: Col = [0.02, 0.025, 0.04, 0.86];

// the game's button ids (main.rs `net_btn`)
const CREATE: u8 = 0;
const JOIN: u8 = 1;
const NAME: u8 = 2;
const PASTE: u8 = 3;
const DRIVE: u8 = 4;
const MODE: u8 = 5;
const LEAVE: u8 = 6;
const COPY: u8 = 7;

pub(in crate::render::hud) fn draw(ui: &mut Ui, o: &OnlineHud) {
    let (w, h, u) = (ui.w, ui.h, ui.u);
    ui.backdrop(1.0);
    ui.header("MULTIPLAYER", &o.sub, None);
    name_chip(ui, o);
    let x0 = 90.0 * u;
    let mut top = 215.0 * u;
    if !o.error.is_empty() {
        let b = &mut *ui.b;
        let tw = b.text_width_b(&o.error, 22.0 * u, false, 0.0);
        let ew = (tw + 70.0 * u).min(w - 2.0 * x0);
        b.rrect(x0, top - 24.0 * u, ew, 48.0 * u, 8.0 * u, [0.35, 0.05, 0.04, 0.85]);
        b.rect(x0, top - 24.0 * u, 6.0 * u, 48.0 * u, RED);
        b.disc(x0 + 30.0 * u, top, 11.0 * u, RED);
        b.text(x0 + 30.0 * u, top, 16.0 * u, "!", DARK, Align::Center, false, 0.1);
        b.text(x0 + 52.0 * u, top, 22.0 * u, &o.error, TEXT, Align::Left, false, 0.0);
    }
    top += 50.0 * u;
    let bottom = h - 130.0 * u;
    match o.phase {
        2 => lobby(ui, o, x0, top, w - 2.0 * x0, bottom - top),
        1 => connecting(ui, o),
        _ => create_or_join(ui, o, x0, top, w - 2.0 * x0, bottom - top),
    }
    let hints: &[(&str, &str, Option<Hit>)] = match o.phase {
        _ if o.name_edit => &[("Type", "Your name", None), ("Enter", "Save", Some(Hit::Confirm))],
        2 => &[("Arrows", "Choose", None), ("Ctrl+C", "Copy code", None), ("Enter", "Select", Some(Hit::Confirm)), ("Esc", "Back", Some(Hit::Back))],
        1 => &[("Esc", "Back", Some(Hit::Back))],
        _ => &[("A-Z 0-9", "Type a code", None), ("Ctrl+V", "Paste", None), ("Arrows", "Choose", None), ("Enter", "Select", Some(Hit::Confirm)), ("Esc", "Back", Some(Hit::Back))],
    };
    ui.hints(h - 60.0 * u, hints);
}

/// "DRIVING AS [name]" at the top right; click (or pick it) to change the name.
fn name_chip(ui: &mut Ui, o: &OnlineHud) {
    let u = ui.u;
    let id = Hit::Net(NAME);
    let on = ui.ease(id, o.focus == NAME || o.name_edit || ui.hovered(id), 14.0);
    let blink = o.name_edit && (ui.t * 2.0).fract() < 0.5;
    let shown = format!("{}{}", o.name, if blink { "_" } else if o.name_edit { " " } else { "" });
    let b = &mut *ui.b;
    let px = 24.0 * u;
    let nw = b.text_width_b(&shown, px, false, 0.08).max(80.0 * u);
    let cw = nw + 76.0 * u;
    let x = ui.w - 90.0 * u - cw;
    let y = 92.0 * u;
    st(b, x - 18.0 * u, y, 17.0 * u, if o.name_edit { "TYPE YOUR NAME" } else { "DRIVING AS" }, [0.85, 0.88, 0.92, 0.9], Align::Right, false, 0.08, u);
    let (c0, c1) = if o.name_edit { (ACC, ORANGE) } else { (mix([1.0, 1.0, 1.0, 0.10], ACC, on * 0.9), mix([1.0, 1.0, 1.0, 0.05], ORANGE, on * 0.9)) };
    b.rrect_g(x, y - 24.0 * u, cw, 48.0 * u, 8.0 * u, c0, c1);
    let tc = if o.name_edit { DARK } else { mix(TEXT, DARK, on) };
    b.slant = 0.21;
    b.text(x + 20.0 * u, y, px, &shown, tc, Align::Left, false, 0.08);
    b.slant = 0.0;
    // a little pencil
    let (px0, py0) = (x + cw - 34.0 * u, y + 8.0 * u);
    b.stroke([px0, py0], [px0 + 13.0 * u, py0 - 13.0 * u], 4.0 * u, 4.0 * u, tc);
    b.tri([[px0 - 3.0 * u, py0 + 3.0 * u], [px0 - 1.0 * u, py0 - 4.0 * u], [px0 + 4.0 * u, py0 + 1.0 * u]], [tc; 3]);
    ui.hit(x, y - 24.0 * u, cw, 48.0 * u, id);
}

/// A button: dark until it is picked or hovered, then the house orange.
fn button(ui: &mut Ui, x: f32, y: f32, bw: f32, bh: f32, id: u8, label: &str, sub: &str, focus: bool, px: f32) {
    let u = ui.u;
    let hid = Hit::Net(id);
    let on = ui.ease(hid, focus || ui.hovered(hid), 14.0);
    ui.hit(x, y, bw, bh, hid);
    let b = &mut *ui.b;
    b.rrect(x + 4.0 * u, y + 7.0 * u, bw, bh, 8.0 * u, [0.0, 0.0, 0.0, 0.25]);
    b.rrect_g(x, y, bw, bh, 8.0 * u, PANEL_TOP, PANEL_BOT);
    if on > 0.01 {
        b.rrect_g(x, y, bw, bh, 8.0 * u, alpha(ACC, on), alpha(ORANGE, on));
    }
    b.rrect_ring(x, y, bw, bh, 8.0 * u, 1.2 * u, [1.0, 1.0, 1.0, 0.12 * (1.0 - on)]);
    let tc = mix(TEXT, DARK, on);
    let ly = if sub.is_empty() { y + bh * 0.5 } else { y + bh * 0.5 - px * 0.38 };
    b.slant = 0.21;
    b.text(x + bw * 0.5, ly, px, label, tc, Align::Center, false, 0.08);
    b.slant = 0.0;
    if !sub.is_empty() {
        b.text(x + bw * 0.5, ly + px * 0.85, px * 0.5, sub, mix(DIM, DARK, on), Align::Center, false, 0.04);
    }
}

/// Five letter boxes, centred on `cx`. `cursor`: the box the next letter goes in.
fn code_boxes(b: &mut HudBuilder, cx: f32, cy: f32, bs: f32, code: &str, cursor: Option<usize>, t: f32, u: f32) {
    let gap = bs * 0.16;
    let total = CODE_LEN as f32 * bs + (CODE_LEN - 1) as f32 * gap;
    let chars: Vec<char> = code.chars().collect();
    for k in 0..CODE_LEN {
        let x = cx - total * 0.5 + k as f32 * (bs + gap);
        let y = cy - bs * 0.62;
        let (bw, bh) = (bs, bs * 1.24);
        b.rrect_g(x, y, bw, bh, 8.0 * u, [0.13, 0.14, 0.19, 0.95], [0.06, 0.07, 0.10, 0.95]);
        if cursor == Some(k) {
            let p = 0.55 + 0.45 * (t * 5.0).sin().abs();
            b.rrect_ring(x, y, bw, bh, 8.0 * u, 3.0 * u, alpha(ACC, p));
            b.rect(x + bw * 0.3, y + bh * 0.78, bw * 0.4, 4.0 * u, alpha(ACC, if (t * 2.0).fract() < 0.5 { 1.0 } else { 0.2 }));
        } else {
            b.rrect_ring(x, y, bw, bh, 8.0 * u, 1.5 * u, [1.0, 1.0, 1.0, if k < chars.len() { 0.35 } else { 0.12 }]);
        }
        if let Some(c) = chars.get(k) {
            b.text(x + bw * 0.5, cy, bs * 0.66, &c.to_string(), TEXT, Align::Center, false, 0.1);
        }
    }
}

fn panel(b: &mut HudBuilder, x: f32, y: f32, pw: f32, ph: f32, u: f32) {
    b.rrect(x + 6.0 * u, y + 10.0 * u, pw, ph, 8.0 * u, [0.0, 0.0, 0.0, 0.25]);
    b.rrect_g(x, y, pw, ph, 8.0 * u, PANEL_TOP, PANEL_BOT);
    b.rrect_ring(x, y, pw, ph, 8.0 * u, 1.2 * u, [1.0, 1.0, 1.0, 0.10]);
}

/// Not in a room: Create on the left, Join (just type) on the right.
fn create_or_join(ui: &mut Ui, o: &OnlineHud, x0: f32, top: f32, aw: f32, ah: f32) {
    let u = ui.u;
    let gap = 28.0 * u;
    let cw = (aw - gap) * 0.5;
    let ch = ah.min(520.0 * u);

    // ---- create
    let id = Hit::Net(CREATE);
    ui.hit(x0, top, cw, ch, id);
    let on = ui.ease(id, o.focus == CREATE || ui.hovered(id), 12.0);
    let (x, y, w1, h1) = ui.card_frame(x0, top, cw, ch, on);
    let clock = ui.clock(id, 0.3 + on);
    ui.b.rrect_g(x, y, w1, h1, 6.0 * u, [0.05, 0.36, 0.27, 0.96], [0.02, 0.09, 0.09, 0.96]);
    super::icons::draw(ui.b, 7, x + w1 * 0.5, y + h1 * 0.38, h1 * 0.42, TEXT, ACC, (ui.age / 0.9).min(1.0), clock, 0.4 + 0.6 * on);
    ui.sheen(x, y, w1, h1, on);
    let b = &mut *ui.b;
    let band = 120.0 * u;
    b.quad([[x, y + h1 - band * 1.5], [x + w1, y + h1 - band * 1.5], [x + w1, y + h1], [x, y + h1]], [[0.0; 4], [0.0; 4], [0.0, 0.0, 0.0, 0.85], [0.0, 0.0, 0.0, 0.85]]);
    it(b, x + 28.0 * u, y + h1 - 74.0 * u, 46.0 * u, "CREATE ROOM", TEXT, Align::Left, false, u);
    let sub = if o.server { format!("New room on {}, get a code to share", o.stage) } else { "No multiplayer server set up yet".into() };
    st(b, x + 30.0 * u, y + h1 - 32.0 * u, 19.0 * u, &sub, mix(DIM, ACC, on), Align::Left, false, 0.0, u);

    // ---- join
    let jx = x0 + cw + gap;
    let id = Hit::Net(JOIN);
    ui.hit(jx, top, cw, ch, id);
    let on = ui.ease(id, o.focus == JOIN || ui.hovered(id), 12.0);
    let (x, y, w1, h1) = ui.card_frame(jx, top, cw, ch, on);
    let b = &mut *ui.b;
    b.rrect_g(x, y, w1, h1, 6.0 * u, [0.10, 0.11, 0.16, 0.94], [0.03, 0.035, 0.06, 0.94]);
    it(b, x + 28.0 * u, y + 56.0 * u, 46.0 * u, "JOIN ROOM", TEXT, Align::Left, false, u);
    st(b, x + 30.0 * u, y + 100.0 * u, 19.0 * u, "Type or paste the code a friend gave you", mix(DIM, ACC, on), Align::Left, false, 0.0, u);
    let bs = (w1 / 7.2).min(104.0 * u);
    let full = o.code.len() >= CODE_LEN;
    let cursor = (!full && o.focus == JOIN).then_some(o.code.len());
    code_boxes(b, x + w1 * 0.5, y + h1 * 0.50, bs, &o.code, cursor, ui.t, u);
    let note = if full { "Press Enter to join" } else if o.code.is_empty() { "Just start typing: it joins on the 5th letter" } else { "Backspace to fix a letter" };
    st(b, x + w1 * 0.5, y + h1 * 0.50 + bs * 0.95, 19.0 * u, note, DIM, Align::Center, false, 0.0, u);
    // paste button along the bottom
    let (pw, ph) = (250.0 * u, 54.0 * u);
    button(ui, x + w1 * 0.5 - pw * 0.5, y + h1 - ph - 26.0 * u, pw, ph, PASTE, "PASTE CODE", "", false, 24.0 * u);
}

/// Waiting for the server.
fn connecting(ui: &mut Ui, o: &OnlineHud) {
    let (w, h, u, t) = (ui.w, ui.h, ui.u, ui.t);
    let (pw, ph) = (640.0 * u, 300.0 * u);
    let (x, y) = (w * 0.5 - pw * 0.5, h * 0.5 - ph * 0.5);
    let b = &mut *ui.b;
    panel(b, x, y, pw, ph, u);
    let (sx, sy) = (x + pw * 0.5, y + 78.0 * u);
    b.ring(sx, sy, 26.0 * u, 33.0 * u, [1.0, 1.0, 1.0, 0.12]);
    let a0 = t * 6.0;
    b.arc_fn(sx, sy, 26.0 * u, 33.0 * u, a0, a0 + 2.4, &|f| alpha(ACC, f));
    it(b, sx, y + 152.0 * u, 38.0 * u, "CONNECTING", TEXT, Align::Center, false, u);
    let what = if o.code.len() == CODE_LEN { format!("Joining room {}", o.code) } else { "Opening a new room".into() };
    st(b, sx, y + 192.0 * u, 21.0 * u, &what, DIM, Align::Center, false, 0.0, u);
    let (bw, bh) = (220.0 * u, 52.0 * u);
    button(ui, sx - bw * 0.5, y + ph - bh - 22.0 * u, bw, bh, LEAVE, "CANCEL", "", o.focus == LEAVE, 22.0 * u);
}

/// In a room: the code to share and the buttons on the left, who is here on the right.
fn lobby(ui: &mut Ui, o: &OnlineHud, x0: f32, top: f32, aw: f32, ah: f32) {
    let u = ui.u;
    let gap = 28.0 * u;
    let lw = (aw - gap) * 0.55;
    let rw = aw - gap - lw;

    // ---- the code
    let code_h = 250.0 * u;
    {
        let b = &mut *ui.b;
        panel(b, x0, top, lw, code_h, u);
        st(b, x0 + 28.0 * u, top + 36.0 * u, 19.0 * u, "ROOM CODE", ACC, Align::Left, false, 0.1, u);
        st(b, x0 + 28.0 * u, top + code_h - 30.0 * u, 18.0 * u, "Friends pick Multiplayer and type this code", DIM, Align::Left, false, 0.0, u);
        let bs = (lw / 8.6).min(96.0 * u);
        code_boxes(b, x0 + 28.0 * u + (CODE_LEN as f32 * 1.16 * bs) * 0.5, top + code_h * 0.50, bs, &o.code, None, ui.t, u);
    }
    let copied = o.copied < 1.6;
    let (cbw, cbh) = (170.0 * u, 56.0 * u);
    button(ui, x0 + lw - cbw - 26.0 * u, top + code_h * 0.5 - cbh * 0.5, cbw, cbh, COPY, if copied { "COPIED!" } else { "COPY" }, "", o.focus == COPY || copied, 24.0 * u);

    // ---- drive, mode, leave
    let by = top + code_h + 24.0 * u;
    let dh = (ah - code_h - 24.0 * u - 90.0 * u).clamp(90.0 * u, 170.0 * u);
    button(ui, x0, by, lw, dh, DRIVE, "DRIVE", &o.stage, o.focus == DRIVE, 52.0 * u);
    let ry = by + dh + 18.0 * u;
    let half = (lw - 18.0 * u) * 0.5;
    button(ui, x0, ry, half, 70.0 * u, MODE, &format!("\u{2039}  {}  \u{203a}", o.mode), "", o.focus == MODE, 24.0 * u);
    button(ui, x0 + half + 18.0 * u, ry, half, 70.0 * u, LEAVE, "LEAVE ROOM", "", o.focus == LEAVE, 24.0 * u);

    // ---- who is here
    let rx = x0 + lw + gap;
    let ph = ry + 70.0 * u - top;
    let b = &mut *ui.b;
    panel(b, rx, top, rw, ph, u);
    st(b, rx + 28.0 * u, top + 36.0 * u, 19.0 * u, &format!("DRIVERS  {}/16", o.players.len()), ACC, Align::Left, false, 0.1, u);
    let row_h = ((ph - 80.0 * u) / o.players.len().max(5) as f32).min(64.0 * u);
    let mut y = top + 70.0 * u + row_h * 0.5;
    for p in &o.players {
        if y > top + ph - row_h * 0.4 {
            break;
        }
        if p.you {
            b.rrect(rx + 14.0 * u, y - row_h * 0.45, rw - 28.0 * u, row_h * 0.9, 6.0 * u, [1.0, 1.0, 1.0, 0.06]);
        }
        let r = (row_h * 0.26).min(16.0 * u);
        b.disc(rx + 44.0 * u, y, r + 2.0 * u, [1.0, 1.0, 1.0, 0.5]);
        b.disc(rx + 44.0 * u, y, r, [p.color[0], p.color[1], p.color[2], 1.0]);
        let px = (row_h * 0.38).min(24.0 * u);
        b.slant = 0.21;
        b.text(rx + 76.0 * u, y - px * 0.32, px, &p.name, TEXT, Align::Left, false, 0.08);
        b.slant = 0.0;
        b.text(rx + 76.0 * u, y + px * 0.62, px * 0.66, &p.car.to_uppercase(), DIM, Align::Left, false, 0.04);
        let right = match (&p.best, p.you) {
            (Some(t), _) => t.clone(),
            (None, true) => "YOU".into(),
            (None, false) => String::new(),
        };
        b.text(rx + rw - 28.0 * u, y, px * 0.85, &right, if p.you && p.best.is_none() { ACC } else { TEXT }, Align::Right, false, 0.08);
        y += row_h;
    }
    if o.players.len() == 1 {
        st(b, rx + rw * 0.5, y + 10.0 * u, 19.0 * u, "Waiting for friends to join...", DIM, Align::Center, false, 0.0, u);
    }
}
