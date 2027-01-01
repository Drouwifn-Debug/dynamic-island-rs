//! Linux preview: renders the island over a fake desktop into PNG files (no window, no Windows needed).
//!   cargo run --release --example preview -- <out_dir> [scale]
//!   (ONLY_LIVE=1 in the environment: only the pictures of the live glass, with their timings;
//!   ONLY_DRAWER=1: only the side drawer)

use dynamic_island::media::{Cmd, Cover, MediaState};
use dynamic_island::pill::{Battery, Clock, IdleText, MusicText};
use dynamic_island::liveglass::LivePic;
use dynamic_island::lyrics::{LyrResult, LyrState};
use dynamic_island::soundview::{MixItem, SoundView};
use dynamic_island::sysview::SysSample;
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

fn fonts() -> Fonts {
    let rd = |p: &str| std::fs::read(p).unwrap();
    Fonts::from_data(
        vec![rd("/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf"), rd("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf")],
        vec![rd("/usr/share/fonts/truetype/liberation/LiberationSans-Bold.ttf")],
    )
    .unwrap()
}

/// Only the pill (and a bit around it).
fn crop_pill(img: &image::RgbImage, scale: f32) -> image::RgbImage {
    let w = (440.0 * scale) as u32;
    let h = (56.0 * scale) as u32;
    let x0 = (img.width() - w) / 2;
    image::imageops::crop_imm(img, x0, 0, w, h).to_image()
}

/// Every mode of the pill, one under another, in one picture.
fn pills(desk: &(usize, usize, Vec<u8>), scale: f32, out: &str) {
    let mut app = App::new(fonts(), scale, (0, 0, desk.0 as i32, desk.1 as i32));
    app.set_clock(Clock { hour: 21, minute: 7, weekday: 3, day: 16, month: 12 });
    let center = (desk.0 as i32 / 2, (24.0 * scale) as i32);
    let mut strips: Vec<image::RgbImage> = Vec::new();
    let run = |app: &mut App, secs: f32, cursor: Option<(i32, i32)>| {
        for _ in 0..(secs * 60.0).round() as i32 {
            app.tick(1.0 / 60.0, cursor);
        }
    };
    let shot = |app: &mut App, strips: &mut Vec<image::RgbImage>| {
        let f = app.render();
        strips.push(crop_pill(&composite(desk, &f), scale));
    };
    let song = |t: &str, a: &str, playing: bool| MediaState { active: true, title: t.into(), artist: a.into(), album: String::new(), source: "Spotify".into(), playing, position_ms: 1000, duration_ms: 200_000 };

    run(&mut app, 0.6, None);
    shot(&mut app, &mut strips); // 1 rest
    run(&mut app, 0.6, Some(center));
    shot(&mut app, &mut strips); // 2 rest, pointer on the pill (the time)
    run(&mut app, 0.5, None);
    let mut o = app.pill_options();
    o.idle_text = IdleText::Clock;
    app.set_pill_options(o);
    run(&mut app, 0.6, None);
    shot(&mut app, &mut strips); // 3 clock
    o.idle_text = IdleText::Date;
    app.set_pill_options(o);
    run(&mut app, 0.6, None);
    shot(&mut app, &mut strips); // 4 date
    o.idle_text = IdleText::Hover;
    app.set_pill_options(o);

    app.set_media(song("Blinding Lights", "The Weeknd", true));
    app.set_cover(Some(fake_cover()));
    run(&mut app, 0.9, None);
    shot(&mut app, &mut strips); // 5 playing
    app.set_media(song("Blinding Lights", "The Weeknd", false));
    run(&mut app, 0.9, None);
    shot(&mut app, &mut strips); // 6 paused
    app.set_media(song("A very long title of a song that does not fit into the pill at all", "Some Artist", true));
    run(&mut app, 0.9, None);
    shot(&mut app, &mut strips); // 7 long title
    o.music_text = MusicText::Both;
    app.set_pill_options(o);
    app.set_media(song("Hey", "Me", true));
    run(&mut app, 0.9, None);
    shot(&mut app, &mut strips); // 8 artist - title, short
    o.music_text = MusicText::Title;
    app.set_pill_options(o);
    app.set_media(song("Blinding Lights", "The Weeknd", true));
    run(&mut app, 0.6, None);

    app.set_volume(0.5, false);
    app.set_volume(0.72, false);
    run(&mut app, 0.5, None);
    shot(&mut app, &mut strips); // 9 volume
    app.set_volume(0.72, true);
    run(&mut app, 0.5, None);
    shot(&mut app, &mut strips); // 10 muted
    run(&mut app, 2.5, None);
    app.set_battery(Some(Battery { percent: 84, charging: false }));
    app.set_battery(Some(Battery { percent: 84, charging: true }));
    run(&mut app, 0.6, None);
    shot(&mut app, &mut strips); // 11 charging
    run(&mut app, 4.8, None);
    app.set_battery(Some(Battery { percent: 14, charging: false }));
    run(&mut app, 0.6, None);
    shot(&mut app, &mut strips); // 12 low battery
    run(&mut app, 5.5, None);
    app.set_timer(Some(5 * 60 - 7));
    run(&mut app, 0.6, None);
    shot(&mut app, &mut strips); // 13 timer
    app.flash_done("Готово", 2.4);
    run(&mut app, 0.6, None);
    shot(&mut app, &mut strips); // 14 done
    run(&mut app, 2.5, None);
    app.flash_event("Созвон с командой в 15:00", 7.0);
    run(&mut app, 0.6, None);
    shot(&mut app, &mut strips); // 15 event
    // pressed pill
    run(&mut app, 7.5, None);
    app.set_timer(None);
    run(&mut app, 0.8, Some(center));
    app.pointer_down(center.0, center.1);
    run(&mut app, 0.4, Some(center));
    shot(&mut app, &mut strips); // 16 pressed

    let (sw, sh) = (strips[0].width(), strips[0].height());
    let mut img = image::RgbImage::new(sw, sh * strips.len() as u32 + 4 * (strips.len() as u32 - 1));
    for (i, st) in strips.iter().enumerate() {
        image::imageops::replace(&mut img, st, 0, (i as u32 * (sh + 4)) as i64);
    }
    img.save(format!("{}/pills.png", out)).unwrap();
    eprintln!("pills: {} states", strips.len());
}

/// A synchronised text of 40 lines, one every 5 seconds; some of the lines are long.
fn fake_lyrics(key: &str) -> LyrResult {
    let texts: Vec<String> = (0..40)
        .map(|i| match i % 4 {
            0 => format!("I said ooh, I'm blinded by the lights {}", i),
            1 => "Can't sleep until I feel your touch".to_string(),
            2 => "Hey".to_string(),
            _ => "I'm running out of time, cause I can see the sun light up the sky".to_string(),
        })
        .collect();
    LyrResult { key: key.to_string(), state: LyrState::Ok, synced: true, times: (0..40).map(|i| i as f32 * 5.0).collect(), texts }
}

fn sys_sample(k: f32) -> SysSample {
    // a busy minute: the load goes up and down
    SysSample {
        cpu: (35.0 + 30.0 * (k * 0.35).sin() + if k > 24.0 { 30.0 } else { 0.0 }).clamp(2.0, 99.0),
        cpu_name: "AMD Ryzen 5 5600 6-Core Processor".into(),
        threads: 12,
        cpu_temp: 58.0 + k * 0.4,
        gpu: (20.0 + 15.0 * (k * 0.5).cos() + k).clamp(1.0, 99.0),
        gpu_name: "NVIDIA GeForce RTX 3060".into(),
        vram: 3.4,
        vram_total: 12.0,
        gpu_temp: 52.0,
        ram: 61.0 + (k * 0.2).sin() * 3.0,
        ram_used: 9.8,
        ram_total: 16.0,
        net_down: (400_000.0 + 1_800_000.0 * (k * 0.3).sin().abs()) * if k as i32 % 7 == 3 { 3.0 } else { 1.0 },
        net_up: 60_000.0 + 90_000.0 * (k * 0.9).cos().abs(),
    }
}

fn tabs(app: &mut App, save: &dyn Fn(&str, &mut App), run: &dyn Fn(&mut App, f32, Option<(i32, i32)>)) {
    let sys = app.tab_point(3);
    let todo = app.tab_point(1);
    let music = app.tab_point(0);
    // click "Система": the plate glides, the grey placeholders shimmer
    app.pointer_down(sys.0, sys.1);
    app.pointer_up(sys.0, sys.1);
    assert_eq!(app.tab(), 3);
    assert!(app.sys_wanted());
    let mut k = 0;
    for step in 0..40 {
        app.tick(1.0 / 60.0, Some(sys));
        if [3, 9, 20, 39].contains(&step) {
            k += 1;
            save(&format!("15_sys_open_{}", k), app);
        }
    }
    // the readings come once a second for a minute; then the cost of a frame that redraws the cards
    for sec in 0..62 {
        app.set_sys(sys_sample(sec as f32));
        run(app, 1.0, Some(sys));
        if sec == 1 {
            save("15_sys_first", app);
        }
    }
    let t = std::time::Instant::now();
    for i in 0..30 {
        app.set_sys(sys_sample(70.0 + i as f32));
        app.tick(1.0 / 60.0, Some(sys));
        let _ = app.render();
    }
    eprintln!("system tab: {:.2} ms per frame (cards drawn again every frame)", t.elapsed().as_secs_f32() * 1000.0 / 30.0);
    save("15_sys_full", app);
    // hot card (the processor is above 90 %)
    let mut s = sys_sample(30.0);
    s.cpu = 96.0;
    s.cpu_temp = 88.0;
    s.gpu_temp = 74.0;
    app.set_sys(s);
    run(app, 1.2, Some(sys));
    save("15_sys_hot", app);
    // a tab that is not ready
    app.pointer_down(todo.0, todo.1);
    app.pointer_up(todo.0, todo.1);
    assert!(!app.sys_wanted());
    run(app, 0.1, Some(todo));
    save("16_soon_fade", app);
    run(app, 0.6, Some(todo));
    save("16_soon", app);
    // back to the music
    app.pointer_down(music.0, music.1);
    app.pointer_up(music.0, music.1);
    run(app, 0.12, Some(music));
    save("17_music_back_fade", app);
    run(app, 0.8, Some(music));
    save("17_music_back", app);
}

fn mix(name: &str, vol: f32, muted: bool, active: bool) -> MixItem {
    MixItem { name: name.into(), vol, muted, active, system: false }
}

/// The tab "Звук": rows that pop in one after another, sliders, the muted look, the bubble of the master slider, scrolling, an empty list.
fn sound(app: &mut App, save: &dyn Fn(&str, &mut App), run: &dyn Fn(&mut App, f32, Option<(i32, i32)>)) {
    let tab = app.tab_point(4);
    app.pointer_down(tab.0, tab.1);
    app.pointer_up(tab.0, tab.1);
    assert_eq!(app.tab(), 4);
    assert!(app.sound_wanted());
    run(app, 0.15, Some(tab));
    save("18_snd_open", app);
    app.set_volume(0.42, false);
    let sys = MixItem { name: String::new(), vol: 1.0, muted: false, active: false, system: true };
    let list = vec![mix("chrome", 0.62, false, true), mix("Spotify", 0.35, false, true), mix("discord", 0.8, true, false), mix("vlc", 0.15, false, false), mix("telegram", 1.0, false, false), mix("notepad", 0.5, false, false), sys];
    app.set_mix(list.clone());
    for (k, t) in [0.05f32, 0.12, 0.2].iter().enumerate() {
        run(app, *t, Some(tab));
        save(&format!("18_snd_rows_{}", k + 1), app);
    }
    run(app, 1.0, Some(tab));
    save("18_snd_full", app);
    // the cost of a frame that draws the tab again (the volume of Windows changes every frame)
    let t = std::time::Instant::now();
    for i in 0..30 {
        app.set_volume(0.42 + 0.005 * (i % 2) as f32 + 0.01 * ((i / 2) as f32), false);
        app.tick(1.0 / 60.0, Some(tab));
        let _ = app.render();
    }
    eprintln!("sound tab: {:.2} ms per frame (list drawn again every frame)", t.elapsed().as_secs_f32() * 1000.0 / 30.0);
    app.set_volume(0.42, false);
    run(app, 0.3, Some(tab));
    // the pointer over a slider: the bar thickens, the knob pops in
    let hov = app.section_point(app.sound().row_slider_at(1, 0.35));
    run(app, 0.4, Some(hov));
    save("19_snd_hover", app);
    // a drag of the slider of Windows: the bubble with the number
    let m0 = app.section_point(SoundView::master_slider_at(0.42));
    app.pointer_move(m0.0, m0.1);
    app.pointer_down(m0.0, m0.1);
    let m1 = app.section_point(SoundView::master_slider_at(0.7));
    app.pointer_move(m1.0, m1.1);
    run(app, 0.4, Some(m1));
    save("19_snd_master_drag", app);
    app.pointer_up(m1.0, m1.1);
    // the mute button of Windows, the wheel over the list
    let mm = app.section_point(SoundView::master_mute_at());
    app.pointer_down(mm.0, mm.1);
    app.pointer_up(mm.0, mm.1);
    app.set_volume(0.7, true);
    run(app, 0.5, Some(mm));
    save("19_snd_master_muted", app);
    app.pointer_down(mm.0, mm.1);
    app.pointer_up(mm.0, mm.1);
    app.set_volume(0.7, false);
    let l = app.section_point((300.0, 250.0));
    app.pointer_move(l.0, l.1);
    app.wheel(-2.0);
    run(app, 0.3, Some(l));
    save("19_snd_scrolled", app);
    app.wheel(5.0);
    // a program quits (the row slides out), another one starts
    let mut next = list.clone();
    next.remove(1);
    next.insert(0, mix("zoom", 0.9, false, true));
    app.set_mix(next);
    run(app, 0.1, Some(l));
    save("19_snd_leaving", app);
    run(app, 0.8, Some(l));
    save("19_snd_changed", app);
    // nothing plays
    app.set_mix(vec![]);
    run(app, 0.6, Some(l));
    save("20_snd_empty", app);
    // back to the music
    let music = app.tab_point(0);
    app.pointer_down(music.0, music.1);
    app.pointer_up(music.0, music.1);
    run(app, 0.8, Some(music));
}

fn todo(app: &mut App, save: &dyn Fn(&str, &mut App), run: &dyn Fn(&mut App, f32, Option<(i32, i32)>)) {
    use dynamic_island::calendar::{stamp, to_text, Now};
    use dynamic_island::field::{Key, Mods};
    use dynamic_island::todoview::TodoView;
    let n = Now::new(2026, 12, 16, 21, 7, 0);
    let events = [(stamp(2026, 12, 16, 21, 12), "Созвон с командой"), (stamp(2026, 12, 17, 15, 30), "Врач"), (stamp(2026, 12, 18, 19, 0), "Кино с друзьями"), (stamp(2026, 12, 20, 11, 0), "День рождения у Миши, не забыть подарок и открытку")];
    let events: String = events.iter().map(|(t, n)| format!("{}\t{}\n", to_text(*t), n)).collect();
    let todos = "00000001\t0\tКупить молоко и хлеб\n00000002\t1\tОтправить отчёт\n00000003\t0\tЗаписаться к стоматологу на следующей неделе и не забыть взять страховой полис с собой\n00000004\t0\tПозвонить маме\n";
    app.set_now(n);
    app.load_todo(todos, &events);
    let tab = app.tab_point(1);
    app.pointer_down(tab.0, tab.1);
    app.pointer_up(tab.0, tab.1);
    assert_eq!(app.tab(), 1);
    run(app, 0.1, Some(tab));
    save("21_todo_open", app);
    run(app, 0.12, Some(tab));
    save("21_todo_rows", app);
    run(app, 1.0, Some(tab));
    save("21_todo_full", app);
    // the pointer over a row of an event and over a task: the "x" shows up
    let p = app.section_point(app.todo().ev_row_point(0));
    run(app, 0.4, Some(p));
    save("22_todo_hover_event", app);
    let p = app.section_point(app.todo().check_point(0));
    app.pointer_move(p.0, p.1);
    run(app, 0.4, Some(p));
    save("22_todo_hover_task", app);
    // a click in the box of events: the keyboard is asked for, the box glows, the caret blinks
    let f = app.section_point(TodoView::ev_field_point());
    app.pointer_move(f.0, f.1);
    app.pointer_down(f.0, f.1);
    app.pointer_up(f.0, f.1);
    assert!(app.keyboard_wanted());
    run(app, 0.4, Some(f));
    save("23_todo_focus", app);
    app.text_input("завтра 10:00 Купить билеты");
    run(app, 0.1, Some(f));
    save("23_todo_typed", app);
    app.key_down(Key::Enter, Mods::default());
    run(app, 0.1, Some(f));
    save("24_todo_added_1", app);
    run(app, 0.8, Some(f));
    save("24_todo_added_2", app);
    // a phrase without a time: the card complains
    app.text_input("привет");
    app.key_down(Key::Enter, Mods::default());
    run(app, 0.45, Some(f));
    save("25_todo_error", app);
    run(app, 3.3, Some(f));
    save("25_todo_error_gone", app);
    // a new task
    let t = app.section_point(TodoView::td_field_point());
    app.pointer_move(t.0, t.1);
    app.pointer_down(t.0, t.1);
    app.pointer_up(t.0, t.1);
    app.text_input("Погладить рубашку");
    run(app, 0.3, Some(t));
    save("26_todo_task_typed", app);
    app.key_down(Key::Enter, Mods::default());
    run(app, 0.15, Some(t));
    save("26_todo_task_added_1", app);
    run(app, 0.6, Some(t));
    save("26_todo_task_added_2", app);
    // ticking the first task off: the ring fills, the text pales, later the task goes down
    let c = app.section_point(app.todo().check_point(0));
    app.pointer_move(c.0, c.1);
    app.pointer_down(c.0, c.1);
    app.pointer_up(c.0, c.1);
    run(app, 0.15, Some(c));
    save("27_todo_checked_1", app);
    run(app, 1.0, Some(c));
    save("27_todo_checked_2", app);
    // a long selection in the box
    app.pointer_down(t.0, t.1);
    app.pointer_up(t.0, t.1);
    app.text_input("и ещё одна очень длинная заметка, которая не помещается в поле");
    app.key_down(Key::Left, Mods { shift: true, ctrl: true });
    app.key_down(Key::Left, Mods { shift: true, ctrl: true });
    run(app, 0.3, Some(t));
    save("28_todo_long_text", app);
    app.key_down(Key::Escape, Mods::default());
    app.key_down(Key::Escape, Mods::default());
    assert!(!app.keyboard_wanted());
    // all tasks done and removed: the empty state
    for _ in 0..8 {
        if app.todo().task_count() == 0 {
            break;
        }
        let d = app.section_point(app.todo().td_del_point(0));
        app.pointer_move(d.0, d.1);
        app.pointer_down(d.0, d.1);
        app.pointer_up(d.0, d.1);
        run(app, 0.3, Some(d));
    }
    save("29_todo_empty", app);
    let music = app.tab_point(0);
    app.pointer_down(music.0, music.1);
    app.pointer_up(music.0, music.1);
    run(app, 0.8, Some(music));
}

fn clip(app: &mut App, save: &dyn Fn(&str, &mut App), run: &dyn Fn(&mut App, f32, Option<(i32, i32)>)) {
    use dynamic_island::field::{Key, Mods};
    app.load_pins("\"Пароль от Wi-Fi: correct-horse-battery\"\n");
    for t in [
        "https://github.com/Drouwifn-Debug/dynamic-island-rs/actions",
        "fn main() {\n    println!(\"hello\");\n}",
        "Встреча в четверг в 15:30, переговорка на третьем этаже, не забыть принести ноутбук и зарядку, а также распечатанный договор с подписями обеих сторон и все приложения к нему",
        "+7 999 123-45-67",
        "Короткий текст",
        "Ещё одна запись, чтобы список стал длиннее экрана",
        "Последняя запись для прокрутки",
    ] {
        app.clipboard_changed(t);
    }
    for k in 1..=6 {
        app.clipboard_changed(&format!("Запись номер {}", k));
    }
    let tab = app.tab_point(5);
    app.pointer_down(tab.0, tab.1);
    app.pointer_up(tab.0, tab.1);
    assert_eq!(app.tab(), 5);
    run(app, 0.1, Some(tab));
    save("30_clip_open", app);
    run(app, 0.12, Some(tab));
    save("30_clip_rows", app);
    run(app, 1.0, Some(tab));
    save("30_clip_full", app);
    // the pointer over a card and over its star
    let c = app.section_point(app.clip().row_point(2));
    app.pointer_move(c.0, c.1);
    run(app, 0.4, Some(c));
    save("31_clip_hover_card", app);
    let st = app.section_point(app.clip().star_point(2));
    app.pointer_move(st.0, st.1);
    run(app, 0.4, Some(st));
    save("31_clip_hover_star", app);
    // a click: the card flashes green
    app.pointer_move(c.0, c.1);
    app.pointer_down(c.0, c.1);
    run(app, 0.1, Some(c));
    save("32_clip_pressed", app);
    app.pointer_up(c.0, c.1);
    run(app, 0.15, Some(c));
    save("32_clip_flash_1", app);
    run(app, 0.6, Some(c));
    save("32_clip_flash_2", app);
    run(app, 0.6, Some(c));
    save("32_clip_flash_3", app);
    // pin the third card
    app.pointer_move(st.0, st.1);
    app.pointer_down(st.0, st.1);
    app.pointer_up(st.0, st.1);
    run(app, 0.4, Some(st));
    save("33_clip_pinned", app);
    // the wheel
    app.pointer_move(c.0, c.1);
    app.wheel(-2.0);
    run(app, 0.5, Some(c));
    save("34_clip_scrolled", app);
    app.wheel(5.0);
    run(app, 0.5, Some(c));
    // the search box
    let f = app.section_point(app.clip().field_point());
    app.pointer_move(f.0, f.1);
    app.pointer_down(f.0, f.1);
    app.pointer_up(f.0, f.1);
    assert!(app.keyboard_wanted());
    run(app, 0.4, Some(f));
    save("35_clip_focus", app);
    app.text_input("запись");
    run(app, 0.4, Some(f));
    save("35_clip_search", app);
    app.text_input(" нетакой");
    run(app, 0.4, Some(f));
    save("36_clip_nothing", app);
    app.key_down(Key::Escape, Mods::default());
    app.key_down(Key::Escape, Mods::default());
    // "Очистить": the history goes, the pins stay
    let x = app.section_point(app.clip().clear_point());
    app.pointer_move(x.0, x.1);
    run(app, 0.3, Some(x));
    save("37_clip_hover_clear", app);
    app.pointer_down(x.0, x.1);
    app.pointer_up(x.0, x.1);
    run(app, 0.15, Some(x));
    save("37_clip_cleared_1", app);
    run(app, 0.8, Some(x));
    save("37_clip_cleared_2", app);
    // nothing at all: every pin taken off, the empty state
    for _ in 0..8 {
        if app.clip().row_count() == 0 {
            break;
        }
        let st = app.section_point(app.clip().star_point(0));
        app.pointer_move(st.0, st.1);
        app.pointer_down(st.0, st.1);
        app.pointer_up(st.0, st.1);
        run(app, 0.3, Some(st));
    }
    assert_eq!(app.clip().row_count(), 0);
    run(app, 0.5, None);
    save("38_clip_empty", app);
    let music = app.tab_point(0);
    app.pointer_down(music.0, music.1);
    app.pointer_up(music.0, music.1);
    run(app, 0.8, Some(music));
}

/// A made-up favicon: a coloured disc with a light letter-like bar, on a see-through square.
fn fake_icon(c: [u8; 3]) -> (u32, u32, Vec<u8>) {
    let n = 64u32;
    let mut v = vec![0u8; (n * n * 4) as usize];
    for y in 0..n {
        for x in 0..n {
            let (dx, dy) = (x as f32 - 31.5, y as f32 - 31.5);
            let d = (dx * dx + dy * dy).sqrt();
            let i = ((y * n + x) * 4) as usize;
            if d < 30.0 {
                let bar = dx.abs() < 5.0 && dy.abs() < 16.0;
                let px = if bar { [255, 255, 255, 255] } else { [c[0], c[1], c[2], 255] };
                v[i..i + 4].copy_from_slice(&px);
            }
        }
    }
    (n, n, v)
}

fn sites(app: &mut App, save: &dyn Fn(&str, &mut App), run: &dyn Fn(&mut App, f32, Option<(i32, i32)>)) {
    use dynamic_island::field::{Key, Mods};
    use dynamic_island::sitesview::SitesHit;
    let click = |app: &mut App, p: (i32, i32)| {
        app.pointer_move(p.0, p.1);
        app.pointer_down(p.0, p.1);
        app.pointer_up(p.0, p.1);
    };
    let tab = app.tab_point(6);
    click(app, tab);
    assert_eq!(app.tab(), 6);
    run(app, 0.1, Some(tab));
    save("40_sites_open", app);
    run(app, 0.2, Some(tab));
    save("40_sites_pop", app);
    run(app, 1.0, Some(tab));
    save("40_sites_letters", app);
    // pictures arrive for two of the four
    app.set_icon("www.youtube.com", Some(fake_icon([255, 0, 0])));
    app.set_icon("github.com", Some(fake_icon([36, 41, 47])));
    run(app, 0.1, Some(tab));
    save("41_sites_icon_fade", app);
    run(app, 0.6, Some(tab));
    save("41_sites_icons", app);
    // the pointer over a tile, and the button down on it
    let t = app.section_point(app.sites().tile_point(2));
    app.pointer_move(t.0, t.1);
    run(app, 0.5, Some(t));
    save("42_sites_hover", app);
    app.pointer_down(t.0, t.1);
    run(app, 0.15, Some(t));
    save("42_sites_pressed", app);
    // let go away from the tile: nothing opens
    let away = app.section_point((300.0, 300.0));
    app.pointer_move(away.0, away.1);
    app.pointer_up(away.0, away.1);
    let _ = app.take_open_url();
    run(app, 0.4, Some(away));
    // the edit mode
    let e = app.section_point(app.sites().edit_point());
    app.pointer_move(e.0, e.1);
    run(app, 0.3, Some(e));
    save("43_sites_hover_edit_button", app);
    click(app, e);
    run(app, 0.12, Some(e));
    save("43_sites_edit_in", app);
    run(app, 0.6, Some(e));
    save("43_sites_edit", app);
    let b = app.section_point(app.sites().badge_point(1));
    app.pointer_move(b.0, b.1);
    run(app, 0.4, Some(b));
    save("43_sites_hover_badge", app);
    click(app, e);
    run(app, 0.6, Some(e));
    // the dialog
    let a = app.section_point(app.sites().add_point());
    app.pointer_move(a.0, a.1);
    run(app, 0.4, Some(a));
    save("44_sites_hover_add", app);
    click(app, a);
    run(app, 0.1, Some(a));
    save("44_dialog_in", app);
    run(app, 0.5, Some(a));
    save("44_dialog_empty", app);
    app.text_input("плохой адрес");
    app.key_down(Key::Enter, Mods::default());
    run(app, 0.08, Some(a));
    save("45_dialog_error_shake", app);
    run(app, 0.6, Some(a));
    save("45_dialog_error", app);
    let ok = app.section_point(app.sites().dialog_point(SitesHit::Ok));
    app.pointer_move(ok.0, ok.1);
    run(app, 0.4, Some(ok));
    save("45_dialog_hover_ok", app);
    let pb = app.section_point(app.sites().dialog_point(SitesHit::Paste));
    app.pointer_move(pb.0, pb.1);
    run(app, 0.4, Some(pb));
    save("45_dialog_hover_paste", app);
    app.key_down(Key::SelectAll, Mods::default());
    app.text_input("www.wikipedia.org/wiki/Rust");
    app.key_down(Key::Tab, Mods::default());
    app.text_input("Википедия");
    run(app, 0.4, Some(pb));
    save("46_dialog_typed", app);
    app.key_down(Key::Enter, Mods::default());
    run(app, 0.1, Some(pb));
    save("46_dialog_out", app);
    run(app, 0.6, Some(pb));
    save("46_sites_added", app);
    // a full list: 14 sites and no tile "Добавить"
    let many: String = (1..=14).map(|i| format!("Сайт номер {}\thttps://site{}.example.org/\n", i, i)).collect();
    app.load_sites(Some(&many));
    let m = app.tab_point(0);
    click(app, m);
    run(app, 0.8, Some(m));
    click(app, tab);
    run(app, 1.5, Some(tab));
    save("47_sites_full", app);
    // and an empty one: only the tile "Добавить"
    app.load_sites(Some(""));
    click(app, m);
    run(app, 0.8, Some(m));
    click(app, tab);
    run(app, 1.0, Some(tab));
    save("47_sites_empty", app);
    click(app, m);
    run(app, 0.8, Some(m));
}

fn shelf(app: &mut App, save: &dyn Fn(&str, &mut App), run: &dyn Fn(&mut App, f32, Option<(i32, i32)>)) {
    use dynamic_island::shelfview::{is_picture, FilePic, ScreenAct, ShelfView};
    // made-up files of the user
    let dir = std::env::temp_dir().join("di-preview-shelf");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("Фото из отпуска")).unwrap();
    let names = ["отчёт за декабрь.docx", "закат.jpg", "бюджет.xlsx", "Очень длинное имя презентации.pptx", "схема.png", "архив.zip"];
    let mut files: Vec<String> = names
        .iter()
        .map(|n| {
            let p = dir.join(n);
            std::fs::write(&p, "x").unwrap();
            p.to_string_lossy().into_owned()
        })
        .collect();
    files.push(dir.join("Фото из отпуска").to_string_lossy().into_owned());
    let tab = app.tab_point(7);
    app.pointer_down(tab.0, tab.1);
    app.pointer_up(tab.0, tab.1);
    run(app, 1.0, Some(tab));
    save("60_shelf_empty", app);
    let zone = app.section_point(ShelfView::zone_point());
    app.pointer_leave();
    app.drag_over(zone.0, zone.1);
    run(app, 0.5, None);
    save("61_shelf_drag_over", app);
    app.drop_files(&files);
    run(app, 0.12, None);
    save("62_shelf_drop_in", app);
    for p in app.take_pic_requests() {
        let pic = if is_picture(&p) {
            // a "photo": a sky and a sun
            let (w, h) = (192u32, 108u32);
            let mut v = Vec::new();
            for y in 0..h {
                for x in 0..w {
                    let sun = ((x as f32 - 130.0).powi(2) + (y as f32 - 50.0).powi(2)).sqrt() < 22.0;
                    let c = if sun { [255, 214, 90] } else if y > 75 { [40, 70, 60] } else { [(60 + y * 2) as u8, 120, 200] };
                    v.extend_from_slice(&[c[0], c[1], c[2], 255]);
                }
            }
            FilePic { w, h, rgba: v, thumb: true }
        } else {
            let c = if p.ends_with("docx") { [42, 86, 180] } else if p.ends_with("xlsx") { [32, 124, 72] } else if p.ends_with("pptx") { [200, 80, 40] } else { [220, 180, 80] };
            let (w, h, rgba) = fake_icon(c);
            FilePic { w, h, rgba, thumb: false }
        };
        app.set_file_pic(&p, Some(pic));
    }
    run(app, 1.0, None);
    save("63_shelf_files", app);
    let t = app.section_point(app.shelf().tile_point(1));
    app.pointer_move(t.0, t.1);
    run(app, 0.5, Some(t));
    save("64_shelf_hover", app);
    let x = app.section_point(app.shelf().remove_point(1));
    app.pointer_move(x.0, x.1);
    run(app, 0.4, Some(x));
    save("64_shelf_hover_x", app);
    app.pointer_down(x.0, x.1);
    app.pointer_up(x.0, x.1);
    run(app, 0.1, Some(x));
    save("64_shelf_removing", app);
    run(app, 0.8, Some(x));
    save("64_shelf_removed", app);
    let b = app.section_point(ShelfView::screen_point(ScreenAct::Area));
    app.pointer_move(b.0, b.1);
    run(app, 0.4, Some(b));
    save("65_shelf_hover_button", app);
    // many files: the zone scrolls
    let more: Vec<String> = (0..20)
        .map(|i| {
            let p = dir.join(format!("файл {i}.txt"));
            std::fs::write(&p, "x").unwrap();
            p.to_string_lossy().into_owned()
        })
        .collect();
    app.drop_files(&more);
    app.pointer_move(zone.0, zone.1);
    run(app, 1.0, Some(zone));
    save("66_shelf_full", app);
    app.wheel(-3.0);
    run(app, 0.6, Some(zone));
    save("66_shelf_scrolled", app);
    let c = app.section_point(app.shelf().clear_point());
    app.pointer_move(c.0, c.1);
    run(app, 0.3, Some(c));
    app.pointer_down(c.0, c.1);
    app.pointer_up(c.0, c.1);
    run(app, 0.08, Some(c));
    save("67_shelf_clearing", app);
    run(app, 0.8, Some(c));
    save("67_shelf_cleared", app);
    let music = app.tab_point(0);
    app.pointer_down(music.0, music.1);
    app.pointer_up(music.0, music.1);
    run(app, 0.8, Some(music));
    let _ = std::fs::remove_dir_all(dir);
}

fn weather(app: &mut App, save: &dyn Fn(&str, &mut App), run: &dyn Fn(&mut App, f32, Option<(i32, i32)>)) {
    use dynamic_island::weather::{CityResult, Day, Forecast, Found, Hour, WxIcon, WxResult};
    let click = |app: &mut App, p: (i32, i32)| {
        app.pointer_move(p.0, p.1);
        app.pointer_down(p.0, p.1);
        app.pointer_up(p.0, p.1);
    };
    let fake = |key: &str, city: &str| {
        let icons = [WxIcon::Sun, WxIcon::PCloud, WxIcon::Cloud, WxIcon::Fog, WxIcon::Drizzle, WxIcon::Rain, WxIcon::Snow, WxIcon::Storm, WxIcon::Moon];
        Forecast {
            key: key.into(),
            city: city.into(),
            lat: 55.75,
            lon: 37.62,
            at: 0,
            temp: -4,
            feels: -9,
            hum: 81,
            wind: 12,
            press: 757,
            uv: 1.0,
            rain_p: 40,
            cond: "Переменная облачность".into(),
            icon: WxIcon::PCloud,
            sunrise: "08:58".into(),
            sunset: "15:58".into(),
            hi: -2,
            lo: -7,
            hours: (0..8).map(|i| Hour { t: if i == 0 { "Сейчас".into() } else { format!("{:02}:00", (14 + i * 2) % 24) }, icon: icons[i], v: -4 - i as i32 }).collect(),
            days: ["Сегодня", "Завтра", "Чт", "Пт", "Сб"].iter().enumerate().map(|(i, d)| Day { d: d.to_string(), icon: icons[(i + 4) % 9], hi: -2 + i as i32, lo: -7 - i as i32 }).collect(),
        }
    };
    let answer = |app: &mut App, city: &str| {
        let r = app.take_weather_request().expect("request");
        let f = fake(&r.key, city);
        app.weather_result(WxResult { seq: r.seq, key: r.key, forecast: Some(f) });
    };
    let tab = app.tab_point(2);
    click(app, tab);
    assert_eq!(app.tab(), 2);
    run(app, 0.5, Some(tab));
    save("50_weather_loading", app);
    answer(app, "Москва");
    run(app, 0.12, Some(tab));
    save("51_weather_pop", app);
    run(app, 1.2, Some(tab));
    save("51_weather", app);
    // the search card
    let a = app.section_point(app.weather().add_point());
    click(app, a);
    run(app, 0.5, Some(a));
    save("52_search_empty", app);
    app.text_input("Каз");
    run(app, 0.45, Some(a));
    let q = app.take_city_request().expect("search");
    let found = |n: &str, s: &str| Found { name: n.into(), sub: s.into(), lat: 55.79, lon: 49.12 };
    app.cities_result(CityResult { id: q.id, ok: true, items: vec![found("Казань", "Татарстан, Россия"), found("Казанское", "Тюменская область, Россия"), found("Казанлык", "Старозагорская область, Болгария")] });
    run(app, 0.6, Some(a));
    save("52_search_results", app);
    let row = app.section_point(app.weather().search_point(dynamic_island::wxview::WxHit::Result(0)));
    click(app, row);
    answer(app, "Казань");
    run(app, 1.2, Some(row));
    save("53_city", app);
    // the pointer over the "×" of the chip
    let d = app.section_point(app.weather().del_point(0).unwrap());
    app.pointer_move(d.0, d.1);
    run(app, 0.4, Some(d));
    save("53_hover_del", app);
    // two rows of chips and a failed forecast
    app.load_cities(Some("sel\t2\nСанкт-Петербург\t59.9\t30.3\nНижний Новгород\t56.3\t44.0\nЮжно-Сахалинск\t46.9\t142.7\nПетропавловск-Камчатский\t53.0\t158.6\nКазань\t55.8\t49.1\nЕкатеринбург\t56.8\t60.6\n"));
    let music = app.tab_point(0);
    click(app, music);
    run(app, 0.4, Some(music));
    click(app, tab);
    let r = app.take_weather_request().expect("request");
    app.weather_result(WxResult { seq: r.seq, key: r.key, forecast: None });
    run(app, 1.2, Some(tab));
    save("54_fail_two_rows", app);
    click(app, music);
    run(app, 0.5, Some(music));
}

fn look(app: &mut App, save: &dyn Fn(&str, &mut App), run: &dyn Fn(&mut App, f32, Option<(i32, i32)>)) {
    use dynamic_island::lookview::LookView;
    let click = |app: &mut App, p: (i32, i32)| {
        app.pointer_move(p.0, p.1);
        app.pointer_down(p.0, p.1);
        app.pointer_up(p.0, p.1);
    };
    let tab = app.tab_point(8);
    click(app, tab);
    assert_eq!(app.tab(), 8);
    run(app, 0.16, Some(tab));
    save("60_look_pop", app);
    run(app, 1.2, Some(tab));
    save("60_look", app);
    let p = app.section_point(LookView::theme_at(4));
    app.pointer_move(p.0, p.1);
    run(app, 0.4, Some(p));
    save("61_hover_theme", app);
    click(app, p);
    let p = app.section_point(LookView::dot_at(11));
    click(app, p);
    run(app, 0.8, Some(p));
    save("62_forest_green", app);
    // the refraction slider under the pointer: its bubble; then dragged to nothing (frosted glass)
    let p = app.section_point(LookView::slider_at(1, 0.85));
    app.pointer_move(p.0, p.1);
    run(app, 0.4, Some(p));
    save("63_hover_slider", app);
    app.pointer_down(p.0, p.1);
    let z = app.section_point(LookView::slider_at(1, 0.0));
    app.pointer_move(z.0, z.1);
    run(app, 0.5, Some(z));
    save("63_drag_frosted", app);
    app.pointer_up(z.0, z.1);
    let p = app.section_point(LookView::switch_at());
    click(app, p);
    run(app, 0.8, Some(p));
    save("64_glass_off", app);
    click(app, p);
    let p = app.section_point(LookView::theme_at(0));
    click(app, p);
    let p = app.section_point(app.look().music_at(2));
    click(app, p);
    run(app, 0.8, Some(p));
    save("65_auto_both", app);
    // the accent on the player
    app.set_media(MediaState { active: true, playing: true, title: "Midnight City".into(), artist: "M83".into(), position_ms: 90_000, duration_ms: 240_000, ..MediaState::default() });
    let music = app.tab_point(0);
    click(app, music);
    run(app, 1.0, Some(music));
    save("66_player_accent", app);
}

/// The droplet on the tab bar: a click far away, then a drag along the bar.
fn droplet(app: &mut App, save: &dyn Fn(&str, &mut App), run: &dyn Fn(&mut App, f32, Option<(i32, i32)>), center: (i32, i32), raw: &[u8]) {
    app.collapse();
    run(app, 1.0, None);
    app.set_media(MediaState { active: true, playing: true, title: "Blinding Lights".into(), artist: "The Weeknd".into(), position_ms: 62_000, duration_ms: 200_000, ..MediaState::default() });
    app.set_cover(Some(fake_cover()));
    run(app, 0.6, None);
    app.pointer_down(center.0, center.1);
    app.pointer_up(center.0, center.1);
    let req = app.take_backdrop_request().unwrap();
    app.provide_backdrop(raw, req.w as usize, req.h as usize);
    run(app, 1.0, Some(center));
    let music = app.tab_point(0);
    app.pointer_move(music.0, music.1);
    app.pointer_down(music.0, music.1);
    app.pointer_up(music.0, music.1);
    run(app, 1.2, Some((music.0, music.1 + 200)));
    save("80_bar_rest", app);
    // hold a tab down: the droplet lifts off the bar
    let p = app.tab_point(1);
    app.pointer_move(p.0, p.1);
    app.pointer_down(p.0, p.1);
    for (k, secs) in [0.05, 0.07, 0.13, 0.25].iter().enumerate() {
        run(app, *secs, Some(p));
        save(&format!("81_lift_{}", k + 1), app);
    }
    // how long a frame takes while the droplet moves (the bar and the droplet are drawn anew)
    {
        let (a, b) = (app.tab_point(1), app.tab_point(8));
        let (mut total, mut worst, n) = (std::time::Duration::ZERO, std::time::Duration::ZERO, 120u32);
        for k in 0..n {
            let x = a.0 + (b.0 - a.0) * (k % 40) as i32 / 40;
            app.pointer_move(x, a.1);
            let t = std::time::Instant::now();
            app.tick(1.0 / 60.0, Some((x, a.1)));
            let _ = app.render();
            let d = t.elapsed();
            total += d;
            worst = worst.max(d);
        }
        eprintln!("droplet drag: avg {:?}, worst {:?} per frame", total / n, worst);
        app.pointer_move(p.0, p.1);
        run(app, 0.6, Some(p));
    }
    // drag it along the bar
    let z = app.tab_point(6);
    for k in 1..=24 {
        let x = p.0 + (z.0 - p.0) * k / 24;
        app.pointer_move(x, p.1);
        run(app, 1.0 / 60.0, Some((x, p.1)));
        if k % 6 == 0 {
            save(&format!("82_drag_{}", k / 6), app);
        }
    }
    run(app, 0.3, Some(z));
    save("82_drag_still", app);
    app.pointer_up(z.0, z.1);
    for (k, secs) in [0.08, 0.1, 0.14, 0.2, 0.5].iter().enumerate() {
        run(app, *secs, Some(z));
        save(&format!("83_land_{}", k + 1), app);
    }
    // a click far away
    let far = app.tab_point(0);
    app.pointer_move(far.0, far.1);
    app.pointer_down(far.0, far.1);
    app.pointer_up(far.0, far.1);
    for (k, secs) in [0.08, 0.06, 0.08, 0.12, 0.2].iter().enumerate() {
        run(app, *secs, Some(far));
        save(&format!("84_click_{}", k + 1), app);
    }
}

fn more(app: &mut App, save: &dyn Fn(&str, &mut App), run: &dyn Fn(&mut App, f32, Option<(i32, i32)>), center: (i32, i32), raw: &[u8]) {
    use dynamic_island::moreview::MoreHit;
    use dynamic_island::timerview::TimerHit;
    let click = |app: &mut App, p: (i32, i32)| {
        app.pointer_move(p.0, p.1);
        app.pointer_down(p.0, p.1);
        app.pointer_up(p.0, p.1);
    };
    let open = |app: &mut App| {
        app.pointer_down(center.0, center.1);
        app.pointer_up(center.0, center.1);
        let req = app.take_backdrop_request().unwrap();
        app.provide_backdrop(raw, req.w as usize, req.h as usize);
        run(app, 1.2, Some(center));
    };
    let tab = app.tab_point(9);
    click(app, tab);
    run(app, 1.0, Some(tab));
    save("70_more", app);
    app.set_autostart(true);
    let p = app.section_point(app.more().point(MoreHit::Switch(2)));
    click(app, p);
    let p = app.section_point(app.more().point(MoreHit::IcsBox));
    click(app, p);
    app.text_input("https://calendar.google.com/calendar/ical/me/basic.ics");
    run(app, 0.6, Some(p));
    save("71_more_typed", app);
    let p = app.section_point(app.more().point(MoreHit::Pomo));
    click(app, p);
    run(app, 1.5, Some((100, 900)));
    save("72_pill_focus", app);
    open(app);
    save("73_timer", app);
    let p = app.section_point(app.timer_view().point(TimerHit::Pause));
    click(app, p);
    run(app, 0.6, Some(p));
    save("74_timer_paused", app);
    let p = app.section_point(app.timer_view().point(TimerHit::Stop));
    click(app, p);
    run(app, 1.5, Some((100, 900)));
}

/// The desktop with a window that was dragged to (x, y): a light body with lines of text and a red title bar.
fn with_window(desk: &(usize, usize, Vec<u8>), x0: i32, y0: i32, w: i32, h: i32, scale: f32) -> (usize, usize, Vec<u8>) {
    let (dw, dh, mut px) = desk.clone();
    for y in y0.max(0)..(y0 + h).min(dh as i32) {
        for x in x0.max(0)..(x0 + w).min(dw as i32) {
            let (u, v) = (((x - x0) as f32 / scale) as i32, ((y - y0) as f32 / scale) as i32);
            let mut c = if v < 16 { [214u8, 68, 58] } else { [250, 250, 252] };
            if v >= 22 && (v / 9) % 2 == 0 && u > 14 && u < (w as f32 / scale) as i32 - 30 - (v * 13 % 90) {
                c = [40, 46, 70];
            }
            if (30..62).contains(&u) && v >= 16 {
                c = [46, 160, 90];
            }
            let o = (y as usize * dw + x as usize) * 3;
            px[o..o + 3].copy_from_slice(&c);
        }
    }
    (dw, dh, px)
}

/// What the magnifier would give: the part of the desktop the island asks for, BGRA.
fn picture(app: &App, desk: &(usize, usize, Vec<u8>)) -> LivePic {
    let (x, y, w, h) = app.live_area().expect("the glass is on");
    let mut bgra = vec![255u8; (w * h * 4) as usize];
    for row in 0..h {
        for col in 0..w {
            let o = ((y + row) as usize * desk.0 + (x + col) as usize) * 3;
            let d = ((row * w + col) * 4) as usize;
            bgra[d..d + 3].copy_from_slice(&[desk.2[o + 2], desk.2[o + 1], desk.2[o]]);
        }
    }
    LivePic { x, y, w: w as usize, h: h as usize, bgra }
}

fn stack(strips: &[image::RgbImage], path: String) {
    let (sw, sh) = (strips[0].width(), strips[0].height());
    let mut img = image::RgbImage::new(sw, (sh + 4) * strips.len() as u32 - 4);
    for (i, st) in strips.iter().enumerate() {
        image::imageops::replace(&mut img, st, 0, (i as u32 * (sh + 4)) as i64);
    }
    img.save(path).unwrap();
}

/// Live glass: a window is dragged under the pill and under the open panel, the glass follows it.
fn live(desk: &(usize, usize, Vec<u8>), scale: f32, out: &str) {
    let screen = (0, 0, desk.0 as i32, desk.1 as i32);
    let mut app = App::new(fonts(), scale, screen);
    let center = (desk.0 as i32 / 2, (24.0 * scale) as i32);
    let s = |v: f32| (v * scale) as i32;
    let step = |app: &mut App, d: &(usize, usize, Vec<u8>), secs: f32, cursor: Option<(i32, i32)>| {
        for _ in 0..(secs * 60.0).round().max(1.0) as i32 {
            let pic = picture(app, d);
            app.provide_live(pic);
            app.tick(1.0 / 60.0, cursor);
            let _ = app.render();
        }
    };
    let zoom = |app: &mut App, d: &(usize, usize, Vec<u8>)| {
        let f = app.render();
        let c = crop_pill(&composite(d, &f), scale);
        image::imageops::resize(&c, c.width() * 2, c.height() * 2, image::imageops::FilterType::Triangle)
    };

    // the pill at rest: a window is dragged from the left to the right under it
    let mut strips = Vec::new();
    for x in [200.0, 440.0, 520.0, 600.0, 660.0, 900.0] {
        let d = with_window(desk, s(x), s(4.0), s(220.0), s(200.0), scale);
        step(&mut app, &d, 0.6, None);
        strips.push(zoom(&mut app, &d));
    }
    stack(&strips, format!("{}/live_pill_rest.png", out));

    // a track plays
    app.set_media(MediaState { active: true, playing: true, title: "Blinding Lights".into(), artist: "The Weeknd".into(), position_ms: 62_000, duration_ms: 200_000, ..MediaState::default() });
    app.set_cover(Some(fake_cover()));
    let mut strips = Vec::new();
    for (x, hover) in [(200.0, false), (560.0, false), (560.0, true), (900.0, true)] {
        let d = with_window(desk, s(x), s(4.0), s(220.0), s(200.0), scale);
        step(&mut app, &d, 0.9, hover.then_some(center));
        strips.push(zoom(&mut app, &d));
    }
    stack(&strips, format!("{}/live_pill_media.png", out));

    // how long a frame of the pill takes when the picture changes at every frame
    let mut total = std::time::Duration::ZERO;
    for k in 0..120 {
        let d = with_window(desk, s(400.0) + k * 3, s(4.0), s(220.0), s(200.0), scale);
        let pic = picture(&app, &d);
        let t = std::time::Instant::now();
        app.provide_live(pic);
        app.tick(1.0 / 60.0, None);
        let _ = app.render();
        total += t.elapsed();
    }
    eprintln!("live pill: {:?} per new picture", total / 120);

    // the panel opens over the window
    let d = with_window(desk, s(330.0), s(30.0), s(360.0), s(240.0), scale);
    step(&mut app, &d, 0.3, None);
    app.pointer_down(center.0, center.1);
    app.pointer_up(center.0, center.1);
    assert!(app.take_backdrop_request().is_some());
    let pic = picture(&app, &d);
    app.provide_live(pic);
    assert_eq!(app.phase(), Phase::Opening);
    let save = |app: &mut App, d: &(usize, usize, Vec<u8>), name: &str| {
        let f = app.render();
        crop(&composite(d, &f), scale).save(format!("{}/{}.png", out, name)).unwrap();
    };
    let mut k = 0;
    for i in 0..48 {
        let pic = picture(&app, &d);
        app.provide_live(pic);
        app.tick(1.0 / 60.0, Some(center));
        if [3, 8, 14, 47].contains(&i) {
            k += 1;
            save(&mut app, &d, &format!("live_open_{}", k));
        }
    }
    step(&mut app, &d, 1.0, Some(center));
    save(&mut app, &d, "live_panel_1");
    let d = with_window(desk, s(620.0), s(120.0), s(360.0), s(240.0), scale);
    step(&mut app, &d, 0.5, Some(center));
    save(&mut app, &d, "live_panel_2");
    let dark = (desk.0, desk.1, desk.2.iter().map(|v| v / 6).collect::<Vec<u8>>());
    step(&mut app, &dark, 0.8, Some(center));
    save(&mut app, &dark, "live_panel_dark");
    let white = (desk.0, desk.1, desk.2.iter().map(|v| 225 + v / 9).collect::<Vec<u8>>());
    step(&mut app, &white, 0.8, Some(center));
    save(&mut app, &white, "live_panel_white");

    // how long a frame of the open panel takes when the picture changes (the platform takes 30 a second)
    let _ = app.take_stats();
    let mut total = std::time::Duration::ZERO;
    let mut worst = std::time::Duration::ZERO;
    for k in 0..90 {
        let d = with_window(desk, s(200.0) + k * 6, s(60.0), s(360.0), s(240.0), scale);
        let pic = picture(&app, &d);
        let t = std::time::Instant::now();
        app.provide_live(pic);
        app.tick(1.0 / 30.0, Some(center));
        let _ = app.render();
        let e = t.elapsed();
        total += e;
        worst = worst.max(e);
    }
    eprintln!("live panel: avg {:?}, worst {:?} per new picture", total / 90, worst);

    let st = app.take_stats();
    let n = st.frames.max(1) as f32;
    eprintln!("  per frame: build {:.2} ms, rim {:.2} ms, shadow {:.2} ms; {} panels, {:.1} ms each; {} frames", st.build_ms / n, st.rim_ms / n, st.shadow_ms / n, st.panel_builds, st.panel_ms / st.panel_builds.max(1) as f32, st.frames);

    // the strip with the tabs: its colour and transparency, on the second page of the glass card of the tab "Вид"
    use dynamic_island::lookview::LookView;
    let d = with_window(desk, s(620.0), s(30.0), s(360.0), s(240.0), scale);
    let click = |app: &mut App, d: &(usize, usize, Vec<u8>), p: (i32, i32)| {
        app.pointer_move(p.0, p.1);
        app.pointer_down(p.0, p.1);
        app.pointer_up(p.0, p.1);
        step(app, d, 0.9, Some(p));
    };
    let tab = app.tab_point(8);
    click(&mut app, &d, tab);
    let p = app.section_point(app.look().page_at(1));
    click(&mut app, &d, p);
    save(&mut app, &d, "live_bar_page");
    let bar = |app: &mut App, d: &(usize, usize, Vec<u8>)| {
        let f = app.render();
        image::imageops::crop_imm(&composite(d, &f), (desk.0 as u32 - s(680.0) as u32) / 2, 0, s(680.0) as u32, s(70.0) as u32).to_image()
    };
    let white = (desk.0, desk.1, desk.2.iter().map(|v| 225 + v / 9).collect::<Vec<u8>>());
    let dark = (desk.0, desk.1, desk.2.iter().map(|v| v / 6).collect::<Vec<u8>>());
    for (name, under) in [("live_bars", &d), ("live_bars_white", &white), ("live_bars_dark", &dark)] {
        let mut strips = Vec::new();
        for (colour, alpha) in [(0usize, 0.8f32), (0, 0.35), (0, 0.99), (1, 0.6), (1, 0.1), (3, 0.5), (4, 0.2), (6, 0.7)] {
            let p = app.section_point(LookView::bar_at(colour));
            click(&mut app, under, p);
            let p = app.section_point(LookView::slider_at(2, alpha));
            click(&mut app, under, p);
            step(&mut app, under, 0.5, None);
            strips.push(bar(&mut app, under));
        }
        stack(&strips, format!("{}/{}.png", out, name));
    }
}

/// The side drawer at the right edge: every state side by side.
fn drawer_scenes(desk: &(usize, usize, Vec<u8>), scale: f32, out: &str) {
    use dynamic_island::drawer::{Drawer, DrawerLook, Item, Opts};
    use dynamic_island::shelfview::FilePic;
    let work = (0, 0, desk.0 as i32, desk.1 as i32);
    let names = ["Проводник", "Блокнот", "Калькулятор", "youtube.com", "Telegram", "Steam", "Фото 2026", "Очень длинное название программы", "Яндекс", "Discord"];
    let items = |n: usize| -> Vec<Item> {
        (0..n)
            .map(|i| {
                let name = names[i % names.len()].to_string();
                let path = if i % 4 == 3 { format!("https://s{i}.ru") } else { format!("C:\\a\\{i}.exe") };
                Item { name, path }
            })
            .collect()
    };
    let icon = |c: [u8; 3]| {
        let mut p = tiny_skia::Pixmap::new(48, 48).unwrap();
        dynamic_island::draw::fill(&mut p, &dynamic_island::draw::rrect(3.0, 3.0, 42.0, 42.0, 10.0).unwrap(), [c[0], c[1], c[2], 255], None);
        dynamic_island::draw::circle(&mut p, 24.0, 24.0, 10.0, [255, 255, 255, 230]);
        FilePic { w: 48, h: 48, rgba: p.take(), thumb: false }
    };
    let pic = |a: (i32, i32, i32, i32)| {
        let mut bgra = Vec::with_capacity((a.2 * a.3 * 4) as usize);
        for y in a.1..a.1 + a.3 {
            for x in a.0..a.0 + a.2 {
                let o = (y as usize * desk.0 + x as usize) * 3;
                bgra.extend_from_slice(&[desk.2[o + 2], desk.2[o + 1], desk.2[o], 255]);
            }
        }
        LivePic { x: a.0, y: a.1, w: a.2 as usize, h: a.3 as usize, bgra }
    };
    let make = |n: usize, look: Option<DrawerLook>| {
        let mut d = Drawer::new(fonts(), scale, work, items(n), Opts::default());
        if let Some(l) = look {
            d.set_pill(l);
        }
        for (i, path) in d.take_icon_requests().into_iter().enumerate() {
            let cols = [[0x2D, 0x7D, 0xE8], [0x34, 0xA8, 0x53], [0xF2, 0x8B, 0x30], [0x8E, 0x5B, 0xD6]];
            d.set_icon(&path, (i % 5 != 4).then(|| icon(cols[i % 4])));
        }
        d
    };
    let run = |d: &mut Drawer, secs: f32| {
        for _ in 0..(secs * 120.0).round().max(1.0) as i32 {
            d.tick(1.0 / 120.0);
            if let Some(a) = d.take_glass_request() {
                d.provide_live(pic(a));
            }
            let _ = d.render();
        }
    };
    let shot = |d: &mut Drawer| {
        let f = d.render();
        let img = composite(desk, &f);
        let (w, h) = ((230.0 * scale) as u32, (400.0 * scale) as u32);
        image::imageops::crop_imm(&img, img.width() - w, (img.height() - h) / 2, w, h).to_image()
    };
    let at = |d: &Drawer, dx: f32, dy: f32| (work.2 - (dx * scale) as i32, d.top_point().1 + (dy * scale) as i32);
    let mut shots = Vec::new();
    let mut d = make(7, None);
    run(&mut d, 1.2);
    shots.push(shot(&mut d));
    let p = d.top_point();
    d.pointer_move(p.0, p.1);
    run(&mut d, 0.8);
    shots.push(shot(&mut d));
    d.pointer_down(p.0, p.1);
    d.pointer_up(p.0, p.1);
    run(&mut d, 0.16);
    shots.push(shot(&mut d));
    run(&mut d, 1.0);
    let (x, y) = at(&d, 80.0, -20.0);
    d.pointer_move(x, y);
    run(&mut d, 0.6);
    shots.push(shot(&mut d));
    d.pointer_menu(x, y);
    run(&mut d, 0.6);
    shots.push(shot(&mut d));
    let song = DrawerLook { base: Some([214, 60, 90]), accent: [255, 140, 70], ..DrawerLook::default() };
    let mut d = make(3, Some(song));
    d.toggle();
    run(&mut d, 1.2);
    shots.push(shot(&mut d));
    let mut d = make(20, Some(DrawerLook { accent: [90, 140, 255], alpha: 20, ..DrawerLook::default() }));
    d.toggle();
    run(&mut d, 1.2);
    shots.push(shot(&mut d));
    let mut d = make(5, Some(DrawerLook { glass: false, base: Some([60, 170, 120]), ..DrawerLook::default() }));
    d.toggle();
    run(&mut d, 1.2);
    shots.push(shot(&mut d));
    let (w, h) = (shots[0].width(), shots[0].height());
    let mut sheet = image::RgbImage::from_pixel(4 * w + 12, 2 * h + 4, image::Rgb([255, 0, 255]));
    for (i, s) in shots.iter().enumerate() {
        image::imageops::replace(&mut sheet, s, ((i as u32 % 4) * (w + 4)) as i64, ((i as u32 / 4) * (h + 4)) as i64);
    }
    sheet.save(format!("{}/drawer.png", out)).unwrap();
}

fn main() {
    let out = std::env::args().nth(1).unwrap_or_else(|| "preview_out".into());
    let scale: f32 = std::env::args().nth(2).and_then(|s| s.parse().ok()).unwrap_or(1.0);
    std::fs::create_dir_all(&out).unwrap();
    let desk = desktop(scale);
    drawer_scenes(&desk, scale, &out);
    if std::env::var_os("ONLY_DRAWER").is_some() {
        return;
    }
    live(&desk, scale, &out);
    if std::env::var_os("ONLY_LIVE").is_some() {
        return;
    }
    pills(&desk, scale, &out);
    let fonts = fonts();
    let screen = (0, 0, desk.0 as i32, desk.1 as i32);
    let mut app = App::new(fonts, scale, screen);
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
    app.set_volume(0.37, false);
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
        if [3, 6, 10, 16, 24, 36].contains(&step) {
            k += 1;
            save(&format!("4_open_{}", k), &mut app);
        }
    }
    eprintln!("opening animation: avg {:?}, worst {:?} per frame", total / 48, worst);
    let st = app.take_stats();
    let n = st.frames.max(1) as f32;
    eprintln!("  per frame: build {:.2} ms, rim {:.2} ms, shadow {:.2} ms (max {:.1})", st.build_ms / n, st.rim_ms / n, st.shadow_ms / n, st.max_ms);
    eprintln!("  panel redrawn {} times, {:.1} ms each", st.panel_builds, st.panel_ms / st.panel_builds.max(1) as f32);
    // the text: the question goes to the internet thread, the answer comes back
    let over_card = Some((center.0 + (10.0 * scale) as i32, (200.0 * scale) as i32));
    let mut asked = None;
    for _ in 0..90 {
        // the search waits 0.7 s of real time for the length of the track
        std::thread::sleep(std::time::Duration::from_millis(10));
        app.tick(1.0 / 60.0, over_card);
        if let Some(r) = app.take_lyrics_request() {
            asked = Some(r.clone());
            app.set_lyrics(fake_lyrics(&r.key));
        }
    }
    eprintln!("lyrics question: {:?}", asked);
    assert!(asked.is_some(), "the island must ask for the lyrics");
    let t0 = std::time::Instant::now();
    for _ in 0..10 {
        let _ = app.render();
    }
    eprintln!("render open panel: {:?} per frame", t0.elapsed() / 10);
    save("5_open", &mut app);

    // the song goes to the next line: frames of the glide
    let (cx, top) = (desk.0 as f32 / 2.0, 10.0 * scale);
    app.set_media(MediaState { active: true, title: "Blinding Lights".into(), artist: "The Weeknd".into(), album: "After Hours".into(), source: "Spotify".into(), playing: true, position_ms: 64_400, duration_ms: 200_000 });
    let mut k = 0;
    let (mut glide_total, mut glide_worst) = (std::time::Duration::ZERO, std::time::Duration::ZERO);
    for step in 0..60 {
        let t = std::time::Instant::now();
        let changed = app.tick(1.0 / 60.0, over_card);
        if changed {
            let _ = app.render();
        }
        glide_total += t.elapsed();
        glide_worst = glide_worst.max(t.elapsed());
        if [14, 20, 24, 30, 40].contains(&step) {
            k += 1;
            save(&format!("12_lyr_glide_{}", k), &mut app);
        }
    }
    eprintln!("lyrics glide: avg {:?}, worst {:?} per frame (tick + render)", glide_total / 60, glide_worst);
    // the wheel over the text
    app.wheel(-2.0);
    run(&mut app, 0.5, over_card);
    save("12_lyr_wheel", &mut app);
    run(&mut app, 4.0, over_card);
    save("12_lyr_back", &mut app);

    // the "Текст" button: off (the player glides to the middle), a hover on the moved play button, and on again
    let btn = (cx - 330.0 * scale + 594.0 * scale, top + 87.0 * scale);
    app.pointer_down(btn.0 as i32, btn.1 as i32);
    app.pointer_up(btn.0 as i32, btn.1 as i32);
    assert_eq!(app.take_lyrics_setting(), Some(false));
    let mut k = 0;
    let (mut off_total, mut off_worst) = (std::time::Duration::ZERO, std::time::Duration::ZERO);
    for step in 0..60 {
        let t = std::time::Instant::now();
        let changed = app.tick(1.0 / 60.0, Some((btn.0 as i32, btn.1 as i32)));
        if changed {
            let _ = app.render();
        }
        off_total += t.elapsed();
        off_worst = off_worst.max(t.elapsed());
        if [3, 8, 14, 24, 40].contains(&step) {
            k += 1;
            save(&format!("13_off_{}", k), &mut app);
        }
    }
    eprintln!("lyrics off: avg {:?}, worst {:?} per frame (tick + render)", off_total / 60, off_worst);
    let pp = (cx, top + 414.3 * scale);
    run(&mut app, 0.4, Some((pp.0 as i32, pp.1 as i32)));
    save("13_off_hover_play", &mut app);
    app.pointer_down(btn.0 as i32, btn.1 as i32);
    app.pointer_up(btn.0 as i32, btn.1 as i32);
    assert_eq!(app.take_lyrics_setting(), Some(true));
    let mut k = 0;
    for step in 0..60 {
        app.tick(1.0 / 60.0, Some((btn.0 as i32, btn.1 as i32)));
        if [4, 12, 24].contains(&step) {
            k += 1;
            save(&format!("14_on_{}", k), &mut app);
        }
    }
    run(&mut app, 0.5, over_card);
    let p = (cx - 330.0 * scale + 169.0 * scale, top + 402.0 * scale);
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
        if [4, 8, 14, 22, 30].contains(&step) {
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

    // 8. the tabs: "Система" (placeholders, then the numbers), a tab that is not ready, and back to the music
    tabs(&mut app, &save, &run);

    // 9. the tab "Звук"
    sound(&mut app, &save, &run);
    todo(&mut app, &save, &run);
    clip(&mut app, &save, &run);
    sites(&mut app, &save, &run);
    shelf(&mut app, &save, &run);
    weather(&mut app, &save, &run);
    look(&mut app, &save, &run);
    more(&mut app, &save, &run, center, &raw);
    droplet(&mut app, &save, &run, center, &raw);
    eprintln!("done");
}
