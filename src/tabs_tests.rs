//! Tests of the tabs of the open island: switching, what is read while "Система" is open, what is remembered.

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
