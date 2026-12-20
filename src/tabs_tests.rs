//! Tests of the tabs of the open island: switching, what is read while "Система" is open, what is remembered.

use crate::media::Cmd;
use crate::soundview::{MixCmd, MixItem, SoundView};
use crate::sysview::SysSample;
use crate::text::Fonts;
use crate::ui::{App, Phase};

fn fonts() -> Option<Fonts> {
    let data = std::fs::read("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf").ok()?;
    Fonts::from_data(vec![data.clone()], vec![data])
}

fn sample() -> SysSample {
    SysSample { cpu: 40.0, cpu_name: "CPU".into(), threads: 8, cpu_temp: 55.0, gpu: 10.0, gpu_name: "GPU".into(), vram: 1.0, vram_total: 8.0, gpu_temp: 50.0, ram: 50.0, ram_used: 8.0, ram_total: 16.0, net_down: 1000.0, net_up: 500.0 }
}

fn run(app: &mut App, secs: f32, cursor: (i32, i32)) {
    for _ in 0..(secs * 60.0).round() as i32 {
        app.tick(1.0 / 60.0, Some(cursor));
        let _ = app.render();
    }
}

fn click(app: &mut App, p: (i32, i32)) {
    app.pointer_down(p.0, p.1);
    app.pointer_up(p.0, p.1);
}

#[test]
fn tabs_switch_and_the_system_is_read_only_while_its_tab_is_open() {
    let Some(f) = fonts() else { return };
    let mut app = App::new(f, 1.0, (0, 0, 1920, 1080));
    app.auto_collapse = false;
    let pill = (960, 24);
    run(&mut app, 0.3, pill);
    click(&mut app, pill);
    app.backdrop_failed();
    run(&mut app, 1.0, pill);
    assert_eq!(app.phase(), Phase::Open);
    assert_eq!(app.tab(), 0);
    assert!(!app.sys_wanted());

    // a click on "Система": its readings are wanted, they are drawn
    let p = app.tab_point(3);
    click(&mut app, p);
    assert_eq!(app.tab(), 3);
    assert!(app.sys_wanted());
    run(&mut app, 0.4, pill);
    app.set_sys(sample());
    run(&mut app, 1.5, pill);

    // another tab: nothing is wanted any more, a late reading is dropped
    let p = app.tab_point(1);
    click(&mut app, p);
    assert_eq!(app.tab(), 1);
    assert!(!app.sys_wanted());
    app.set_sys(sample());
    run(&mut app, 0.5, pill);

    // a click on the open tab changes nothing; the music is back
    let p = app.tab_point(1);
    click(&mut app, p);
    assert_eq!(app.tab(), 1);
    let p = app.tab_point(0);
    click(&mut app, p);
    assert_eq!(app.tab(), 0);
    run(&mut app, 0.5, pill);
}

#[test]
fn the_island_remembers_the_open_tab() {
    let Some(f) = fonts() else { return };
    let mut app = App::new(f, 1.0, (0, 0, 1920, 1080));
    app.auto_collapse = false;
    let pill = (960, 24);
    run(&mut app, 0.3, pill);
    click(&mut app, pill);
    app.backdrop_failed();
    run(&mut app, 1.0, pill);
    let p = app.tab_point(3);
    click(&mut app, p);
    assert!(app.sys_wanted());
    // closing: nothing is wanted; opening again: the same tab, and it is wanted again
    app.collapse();
    assert!(!app.sys_wanted());
    run(&mut app, 1.0, (0, 600));
    assert_eq!(app.phase(), Phase::Collapsed);
    click(&mut app, pill);
    app.backdrop_failed();
    run(&mut app, 1.0, pill);
    assert_eq!(app.tab(), 3);
    assert!(app.sys_wanted());
}

fn item(name: &str, vol: f32, muted: bool, active: bool) -> MixItem {
    MixItem { name: name.to_string(), vol, muted, active, system: false }
}

#[test]
fn the_sound_tab_lists_programs_and_sends_what_the_user_does() {
    let Some(f) = fonts() else { return };
    let mut app = App::new(f, 1.0, (0, 0, 1920, 1080));
    app.auto_collapse = false;
    let pill = (960, 24);
    run(&mut app, 0.3, pill);
    click(&mut app, pill);
    app.backdrop_failed();
    run(&mut app, 1.0, pill);

    // the tab: the list of programs is wanted only while it is open
    assert!(!app.sound_wanted());
    let p = app.tab_point(4);
    click(&mut app, p);
    assert_eq!(app.tab(), 4);
    assert!(app.sound_wanted());
    run(&mut app, 0.3, pill);
    app.set_mix(vec![item("vlc", 0.5, false, true), item("chrome", 0.8, true, false)]);
    run(&mut app, 0.8, pill);
    assert_eq!(app.sound().rows(), 2);

    // a click on the slider of the first program: 25 %
    let q = app.section_point(app.sound().row_slider_at(0, 0.25));
    app.pointer_down(q.0, q.1);
    app.pointer_up(q.0, q.1);
    assert_eq!(app.take_mix_commands(), vec![MixCmd::Volume("vlc".into(), 0.25)]);
    // the mute button of the second one: it was muted, so it is un-muted
    let q = app.section_point(app.sound().row_mute_at(1));
    click(&mut app, q);
    assert_eq!(app.take_mix_commands(), vec![MixCmd::Mute("chrome".into(), false)]);
    // the wheel over a slider: 4 % a notch
    let q = app.section_point(app.sound().row_slider_at(0, 0.5));
    app.pointer_move(q.0, q.1);
    app.wheel(1.0);
    assert_eq!(app.take_mix_commands(), vec![MixCmd::Volume("vlc".into(), 0.29)]);
    assert!(app.take_commands().is_empty(), "the wheel over a program does not touch the volume of Windows");

    // the volume of Windows: a drag sets it, a late answer of Windows does not take the slider away, the mute button toggles
    let q = app.section_point(SoundView::master_slider_at(0.6));
    app.pointer_down(q.0, q.1);
    assert_eq!(app.take_commands(), vec![Cmd::Volume(0.6)]);
    app.set_volume(0.1, false);
    let q2 = app.section_point(SoundView::master_slider_at(0.7));
    app.pointer_move(q2.0, q2.1);
    app.pointer_up(q2.0, q2.1);
    assert_eq!(app.take_commands(), vec![Cmd::Volume(0.7)]);
    let q = app.section_point(SoundView::master_mute_at());
    click(&mut app, q);
    assert_eq!(app.take_commands(), vec![Cmd::ToggleMute]);
    run(&mut app, 0.3, pill);

    // another tab: nothing is wanted, a late list is dropped, nothing is held
    let p = app.tab_point(0);
    click(&mut app, p);
    assert!(!app.sound_wanted());
    app.set_mix(vec![item("zoom", 0.5, false, true)]);
    assert_eq!(app.sound().rows(), 2);
    run(&mut app, 0.5, pill);
}
