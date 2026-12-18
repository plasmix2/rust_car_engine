# Water demo in the browser

The same demo (`../main.rs`, `../gfx.rs`, shaders) built to WebAssembly with wgpu's WebGPU backend,
for Safari on iPhone/iPad (iOS 26+, or the WebGPU feature flag on older iOS) and desktop Chrome/Edge.
It's its own package so the game's desktop-only crates (audio, gamepads, TLS) stay out of it.

    rustup target add wasm32-unknown-unknown
    cargo install wasm-bindgen-cli --version 0.2.100
    examples/water_demo/web/build.sh          # -> examples/water_demo/web/dist
    python3 -m http.server -d examples/water_demo/web/dist 8000

Phone controls: drag on the picture to look round, ◀ ▶ steer, ▲ ▼ gas/brake (switches the
autopilot off), and buttons for autopilot, camera, time of day, quality (starts on LOW) and jumping
to the beach / ford / lake. Keyboard keys work too on a computer.

Differences from the desktop build (`web.rs` has the glue): the GPU starts asynchronously, the
terrain is built on one thread, the render size is capped at 1600 px on the long side, the status
line is in the page, it starts at the beach, and F12 screenshots don't work.

`.github/workflows/water-demo-web.yml` builds it and puts it on GitHub Pages (enable Pages with
source "GitHub Actions" once).
