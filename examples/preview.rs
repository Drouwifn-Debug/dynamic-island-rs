//! Linux preview: renders the island over a fake desktop into PNG files (no window, no Windows needed).
//!   cargo run --release --example preview -- <out_dir> [scale]

use dynamic_island::media::{Cmd, Cover, MediaState};
use dynamic_island::text::Fonts;
use dynamic_island::ui::{App, Frame, Phase};

const SW: usize = 1280;
const SH: usize = 800;

/// A fake desktop: gradient, windows with lines of "text", a bright disc and stripes (to see the refraction).
fn desktop(scale: f32) -> (usize, usize, Vec<u8>) {
    let (w, h) = ((SW as f32 * scale) as usize, (SH as f32 * scale) as usize);
    let mut px = vec![0u8; w * h * 3];
    for y in 0..h {
        for x in 0..w {
            let (fx, fy) = (x as f32 / w as f32, y as f32 / h as f32);
            let mut c = [30.0 + 90.0 * fx, 60.0 + 60.0 * fy, 150.0 - 40.0 * fx + 30.0 * fy];
            // a "window" with a title bar and text lines
            let (wx0, wy0, wx1, wy1) = ((0.12 * w as f32) as usize, (0.0 * h as f32) as usize, (0.55 * w as f32) as usize, (0.55 * h as f32) as usize);
            if x >= wx0 && x < wx1 && y >= wy0 && y < wy1 {
                c = [245.0, 245.0, 248.0];
                if y < wy0 + (30.0 * scale) as usize {
                    c = [225.0, 228.0, 235.0];
                } else if ((y as f32 / scale) as usize / 18) % 2 == 0 && x > wx0 + 24 && x < wx1 - 60 - ((y as f32 / scale) as usize * 7 % 120) {
                    c = [70.0, 74.0, 90.0];
                }
            }
            // a dark window on the right
            let (dx0, dx1, dy1) = ((0.58 * w as f32) as usize, (0.95 * w as f32) as usize, (0.6 * h as f32) as usize);
            if x >= dx0 && x < dx1 && y < dy1 {
                c = [28.0, 30.0, 38.0];
                if ((y as f32 / scale) as usize / 16) % 2 == 0 && x > dx0 + 20 && x < dx1 - 40 - ((y as f32 / scale) as usize * 11 % 150) {
                    c = [120.0, 200.0, 140.0];
                }
            }
            // bright disc
            let (ddx, ddy) = (x as f32 - 0.8 * w as f32, y as f32 - 0.35 * h as f32);
            if (ddx * ddx + ddy * ddy).sqrt() < 60.0 * scale {
                c = [255.0, 190.0, 60.0];
            }
            // diagonal stripes at the bottom
            if y > (0.7 * h as f32) as usize && ((x + y) / (24.0 * scale) as usize) % 2 == 0 {
                c = [c[0] * 0.55 + 100.0, c[1] * 0.55 + 30.0, c[2] * 0.55 + 60.0];
            }
            let o = (y * w + x) * 3;
            px[o] = c[0].clamp(0.0, 255.0) as u8;
            px[o + 1] = c[1].clamp(0.0, 255.0) as u8;
            px[o + 2] = c[2].clamp(0.0, 255.0) as u8;
        }
    }
    (w, h, px)
}

fn fake_cover() -> Cover {
    let n = 300usize;
    let mut rgba = vec![255u8; n * n * 4];
    for y in 0..n {
        for x in 0..n {
            let (fx, fy) = (x as f32 / n as f32, y as f32 / n as f32);
            let mut c = [235.0 - 90.0 * fy, 90.0 + 60.0 * fx, 120.0 + 90.0 * fy];
            let (dx, dy) = (x as f32 - 150.0, y as f32 - 150.0);
            let d = (dx * dx + dy * dy).sqrt();
            if d < 70.0 {
                c = [250.0, 215.0, 90.0];
            } else if d < 100.0 && (d as i32 / 8) % 2 == 0 {
                c = [30.0, 20.0, 60.0];
            }
            let o = (y * n + x) * 4;
            rgba[o] = c[0] as u8;
            rgba[o + 1] = c[1] as u8;
            rgba[o + 2] = c[2] as u8;
        }
    }
    Cover { w: n, h: n, rgba }
}

fn composite(desk: &(usize, usize, Vec<u8>), f: &Frame) -> image::RgbImage {
    let (dw, dh, dp) = desk;
    let mut img = image::RgbImage::new(*dw as u32, *dh as u32);
    for y in 0..*dh {
        for x in 0..*dw {
            let o = (y * dw + x) * 3;
            img.put_pixel(x as u32, y as u32, image::Rgb([dp[o], dp[o + 1], dp[o + 2]]));
        }
    }
    for y in 0..f.h as i32 {
        for x in 0..f.w as i32 {
            let (sx, sy) = (x + f.x, y + f.y);
            if sx < 0 || sy < 0 || sx >= *dw as i32 || sy >= *dh as i32 {
                continue;
            }
            let o = ((y as u32 * f.w + x as u32) * 4) as usize;
            let (b, g, r, a) = (f.bgra[o] as u32, f.bgra[o + 1] as u32, f.bgra[o + 2] as u32, f.bgra[o + 3] as u32);
            let p = img.get_pixel_mut(sx as u32, sy as u32);
            for (k, v) in [r, g, b].iter().enumerate() {
                p.0[k] = (v + (p.0[k] as u32 * (255 - a) + 127) / 255).min(255) as u8;
            }
        }
    }
    img
}

fn crop(img: &image::RgbImage, scale: f32) -> image::RgbImage {
    let w = (780.0 * scale) as u32;
    let h = (640.0 * scale) as u32;
    let x0 = (img.width() - w) / 2;
    image::imageops::crop_imm(img, x0, 0, w, h.min(img.height())).to_image()
}

fn main() {
    let out = std::env::args().nth(1).unwrap_or_else(|| "preview_out".into());
    let scale: f32 = std::env::args().nth(2).and_then(|s| s.parse().ok()).unwrap_or(1.0);
    std::fs::create_dir_all(&out).unwrap();
    let rd = |p: &str| std::fs::read(p).unwrap();
    let fonts = Fonts::from_data(
        vec![rd("/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf"), rd("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf")],
        vec![rd("/usr/share/fonts/truetype/liberation/LiberationSans-Bold.ttf")],
    )
    .unwrap();
    let desk = desktop(scale);
    let screen = (0, 0, desk.0 as i32, desk.1 as i32);
    let mut app = App::new(fonts, scale, screen);
    app.auto_collapse = false;
    let center = (desk.0 as i32 / 2, (24.0 * scale) as i32);
    let save = |name: &str, app: &mut App| {
        let f = app.render();
        crop(&composite(&desk, &f), scale).save(format!("{}/{}.png", out, name)).unwrap();
    };
    let run = |app: &mut App, secs: f32, cursor: Option<(i32, i32)>| {
        let n = (secs * 60.0).round() as i32;
        for _ in 0..n {
            app.tick(1.0 / 60.0, cursor);
        }
    };

    // 1. idle pill
    run(&mut app, 0.5, None);
    save("1_idle", &mut app);

    // 2. a track plays, the pointer is on the pill
    app.set_media(MediaState { active: true, title: "Blinding Lights".into(), artist: "The Weeknd".into(), album: "After Hours".into(), source: "Spotify".into(), playing: true, position_ms: 62_000, duration_ms: 200_000 });
    app.set_cover(Some(fake_cover()));
    app.set_volume(0.37);
    run(&mut app, 0.7, None);
    save("2_media", &mut app);
    run(&mut app, 0.4, Some(center));
    save("3_media_hover", &mut app);

    // 3. click -> open (frames during the animation)
    app.pointer_down(center.0, center.1);
    app.pointer_up(center.0, center.1);
    let req = app.take_backdrop_request().expect("backdrop request");
    // fake grab of the screen (BGRA)
    let mut raw = vec![0u8; (req.w * req.h * 4) as usize];
    for y in 0..req.h {
        for x in 0..req.w {
            let (sx, sy) = ((req.x + x) as usize, (req.y + y) as usize);
            let o = (sy * desk.0 + sx) * 3;
            let d = ((y * req.w + x) * 4) as usize;
            raw[d] = desk.2[o + 2];
            raw[d + 1] = desk.2[o + 1];
            raw[d + 2] = desk.2[o];
            raw[d + 3] = 255;
        }
    }
    let t0 = std::time::Instant::now();
    app.provide_backdrop(&raw, req.w as usize, req.h as usize);
    eprintln!("lens + snapshot: {:?}", t0.elapsed());
    assert_eq!(app.phase(), Phase::Opening);
    let mut k = 0;
    let _ = app.take_stats();
    let mut worst = std::time::Duration::ZERO;
    let mut total = std::time::Duration::ZERO;
    for step in 0..48 {
        app.tick(1.0 / 60.0, Some(center));
        let t = std::time::Instant::now();
        let _ = app.render();
        let d = t.elapsed();
        total += d;
        worst = worst.max(d);
        if [6, 12, 20, 30].contains(&step) {
            k += 1;
            save(&format!("4_open_{}", k), &mut app);
        }
    }
    eprintln!("opening animation: avg {:?}, worst {:?} per frame", total / 48, worst);
    let st = app.take_stats();
    let n = st.frames.max(1) as f32;
    eprintln!("  per frame: build {:.2} ms, rim {:.2} ms, swap {:.2} ms (max {:.1})", st.build_ms / n, st.rim_ms / n, st.swap_ms / n, st.max_ms);
    eprintln!("  panel redrawn {} times, {:.1} ms each", st.panel_builds, st.panel_ms / st.panel_builds.max(1) as f32);
    run(&mut app, 0.6, Some((center.0 + (10.0 * scale) as i32, (200.0 * scale) as i32)));
    let t0 = std::time::Instant::now();
    for _ in 0..10 {
        let _ = app.render();
    }
    eprintln!("render open panel: {:?} per frame", t0.elapsed() / 10);
    save("5_open", &mut app);

    // 4. pointer on the play button
    let (cx, top) = (desk.0 as f32 / 2.0, 10.0 * scale);
    let p = (cx - 330.0 * scale + 168.0 * scale, top + 402.0 * scale);
    run(&mut app, 0.3, Some((p.0 as i32, p.1 as i32)));
    save("6_open_hover_play", &mut app);
    // pointer on the progress bar
    let p = (cx - 330.0 * scale + 200.0 * scale, top + 342.0 * scale);
    run(&mut app, 0.3, Some((p.0 as i32, p.1 as i32)));
    save("7_open_hover_bar", &mut app);

    // 5. click on play -> command
    let q = (cx - 330.0 * scale + 168.0 * scale, top + 402.0 * scale);
    app.pointer_down(q.0 as i32, q.1 as i32);
    app.pointer_up(q.0 as i32, q.1 as i32);
    assert_eq!(app.take_commands(), vec![Cmd::TogglePlay]);
    run(&mut app, 0.3, Some((q.0 as i32, q.1 as i32)));
    save("8_paused", &mut app);

    // 6. close
    let c = (cx - 330.0 * scale + 630.0 * scale, top + 30.0 * scale);
    app.pointer_down(c.0 as i32, c.1 as i32);
    app.pointer_up(c.0 as i32, c.1 as i32);
    let mut k = 0;
    for step in 0..60 {
        app.tick(1.0 / 60.0, Some((c.0 as i32, c.1 as i32)));
        if [5, 12, 20, 28].contains(&step) {
            k += 1;
            save(&format!("9_close_{}", k), &mut app);
        }
    }
    run(&mut app, 0.5, None);
    assert_eq!(app.phase(), Phase::Collapsed);
    save("10_closed", &mut app);

    // 7. open without a track
    app.set_media(MediaState::default());
    app.set_cover(None);
    run(&mut app, 0.6, None);
    app.pointer_down(center.0, center.1);
    app.pointer_up(center.0, center.1);
    let req = app.take_backdrop_request().unwrap();
    app.provide_backdrop(&raw, req.w as usize, req.h as usize);
    run(&mut app, 1.2, Some(center));
    save("11_open_empty", &mut app);
    eprintln!("done");
}
