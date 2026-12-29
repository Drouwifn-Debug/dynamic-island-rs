//! Tests of the tabs of the open island: switching, what is read while "Система" is open, what is remembered.

use crate::calendar::{stamp, Now};
use crate::field::{Key, Mods};
use crate::ics::IcsEvent;
use crate::liveglass::LivePic;
use crate::media::Cmd;
use crate::moreview::MoreHit;
use crate::timerview::TimerHit;
use crate::soundview::{MixCmd, MixItem, SoundView};
use crate::sysview::SysSample;
use crate::text::Fonts;
use crate::ui::{App, Phase, Request};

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

#[test]
fn the_todo_tab_takes_tasks_and_events_and_asks_for_the_keyboard_only_while_a_box_is_in_use() {
    use crate::calendar::{stamp, to_text, Now};
    use crate::field::{Key, Mods};
    use crate::todoview::TodoView;
    let Some(f) = fonts() else { return };
    let mut app = App::new(f, 1.0, (0, 0, 1920, 1080));
    let pill = (960, 24);
    // Wednesday 16 December 2026, 21:07
    app.set_now(Now::new(2026, 12, 16, 21, 7, 0));
    app.load_todo("00000001\t0\tкупить молоко\n00000002\t1\tотчёт\nbroken line\n", &format!("{}\tВрач\n", to_text(stamp(2026, 12, 17, 15, 30))));
    assert_eq!(app.take_todo_save(), None, "loading is not a change");
    run(&mut app, 0.3, pill);
    click(&mut app, pill);
    app.backdrop_failed();
    run(&mut app, 1.0, pill);

    assert!(!app.keyboard_wanted());
    let p = app.tab_point(1);
    click(&mut app, p);
    assert_eq!(app.tab(), 1);
    run(&mut app, 0.8, p);
    assert_eq!(app.todo().task_count(), 2);
    assert_eq!(app.todo().hero_lines(), ("Через 18 ч 23 мин".to_string(), "Врач".to_string(), "Завтра · 15:30".to_string()));
    assert!(!app.keyboard_wanted(), "looking at the tab does not take the keyboard");

    // a click in the box of tasks: the keyboard is wanted, text goes there, Enter makes a task
    let t = app.section_point(TodoView::td_field_point());
    click(&mut app, t);
    assert!(app.keyboard_wanted());
    app.text_input("Позвонить маме");
    app.key_down(Key::Enter, Mods::default());
    run(&mut app, 0.3, t);
    assert_eq!(app.todo().task_texts(), vec![("Позвонить маме".to_string(), false), ("купить молоко".to_string(), false), ("отчёт".to_string(), true)]);
    let (todos, events) = app.take_todo_save().expect("the new task is written");
    assert!(todos.contains("\t0\tПозвонить маме\n") && todos.contains("\t1\tотчёт\n"));
    assert!(events.contains("2026-12-17T15:30\tВрач"));
    assert_eq!(app.take_todo_save(), None);

    // a phrase for the box of events: a new event, the card shows the nearest one
    let e = app.section_point(TodoView::ev_field_point());
    click(&mut app, e);
    app.text_input("через 20 мин чай");
    app.key_down(Key::Enter, Mods::default());
    run(&mut app, 0.5, e);
    assert_eq!(app.todo().hero_lines().1, "чай");
    assert_eq!(app.todo().event_rows(), 1);
    assert!(app.take_todo_save().unwrap().1.contains("2026-12-16T21:27\tчай"));
    // a phrase without a time: an error in the card, nothing is added, the text stays in the box
    app.text_input("привет");
    app.key_down(Key::Enter, Mods::default());
    assert_eq!(app.todo().hero_lines().0, "Не понял время");
    assert_eq!(app.take_todo_save(), None);
    run(&mut app, 3.5, e);
    assert_eq!(app.todo().hero_lines().0, "Через 20 мин");

    // ticking a task off writes the file, the finished one goes down after a moment
    let c = app.section_point(app.todo().check_point(0));
    click(&mut app, c);
    assert_eq!(app.todo().open_task_count(), 1);
    assert!(app.take_todo_save().unwrap().0.contains("\t1\tПозвонить маме\n"));
    run(&mut app, 1.0, c);
    assert_eq!(app.todo().task_texts()[0], ("купить молоко".to_string(), false));
    // the "x" of a task
    let d = app.section_point(app.todo().td_del_point(0));
    click(&mut app, d);
    run(&mut app, 0.4, d);
    assert_eq!(app.todo().task_count(), 2);
    assert!(!app.take_todo_save().unwrap().0.contains("купить молоко"));

    // Esc clears the box, a second Esc lets go of the keyboard; another tab and the island closing do the same
    assert!(app.keyboard_wanted());
    app.key_down(Key::Escape, Mods::default());
    assert!(app.keyboard_wanted());
    app.key_down(Key::Escape, Mods::default());
    assert!(!app.keyboard_wanted());
    click(&mut app, t);
    assert!(app.keyboard_wanted());
    let music = app.tab_point(0);
    click(&mut app, music);
    assert!(!app.keyboard_wanted());
    let p = app.tab_point(1);
    click(&mut app, p);
    click(&mut app, t);
    assert!(app.keyboard_wanted());
    app.keyboard_lost();
    assert!(!app.keyboard_wanted(), "another program took the keyboard");
    app.text_input("не попадёт");
    click(&mut app, t);
    app.collapse();
    assert!(!app.keyboard_wanted());
}

#[test]
fn the_clipboard_tab_copies_pins_searches_and_asks_for_the_keyboard_only_while_the_box_is_in_use() {
    use crate::field::{Key, Mods};
    let Some(f) = fonts() else { return };
    let mut app = App::new(f, 1.0, (0, 0, 1920, 1080));
    let pill = (960, 24);
    app.load_pins("\"закреплённое\"\nbroken\n");
    assert_eq!(app.take_pins_save(), None, "loading is not a change");
    // the history fills up while the island is closed
    app.clipboard_changed("первый текст");
    app.clipboard_changed("второй текст");
    app.clipboard_changed("  ");
    assert_eq!(app.clip().history().len(), 2);
    run(&mut app, 0.3, pill);
    click(&mut app, pill);
    app.backdrop_failed();
    run(&mut app, 1.0, pill);

    let p = app.tab_point(5);
    click(&mut app, p);
    assert_eq!(app.tab(), 5);
    run(&mut app, 0.8, p);
    assert!(!app.keyboard_wanted(), "looking at the tab does not take the keyboard");
    // the pinned one first, then the newest
    let texts: Vec<_> = app.clip().row_texts();
    assert_eq!(texts, vec![("закреплённое".to_string(), true), ("второй текст".to_string(), false), ("первый текст".to_string(), false)]);

    // a click on a card: the text goes to the clipboard, and the echo of our own write changes nothing
    let c = app.section_point(app.clip().row_point(1));
    click(&mut app, c);
    assert_eq!(app.take_clipboard().as_deref(), Some("второй текст"));
    app.clipboard_changed("второй текст");
    run(&mut app, 0.3, c);
    assert_eq!(app.clip().history()[0], "второй текст");
    assert_eq!(app.clip().history().len(), 2);
    assert_eq!(app.take_pins_save(), None);

    // the star pins and unpins, every change is written
    let st = app.section_point(app.clip().star_point(2));
    click(&mut app, st);
    assert_eq!(app.take_clipboard(), None, "the star does not copy");
    let saved = app.take_pins_save().expect("a pin is written");
    assert!(saved.contains("первый текст") && saved.contains("закреплённое"));
    assert_eq!(app.clip().row_texts()[0], ("первый текст".to_string(), true));
    let st = app.section_point(app.clip().star_point(0));
    click(&mut app, st);
    assert!(!app.take_pins_save().unwrap().contains("первый текст"));

    // a new text arrives while the tab is open
    app.clipboard_changed("привет, мир");
    run(&mut app, 0.3, c);
    assert_eq!(app.clip().row_texts()[1], ("привет, мир".to_string(), false));

    // search: a click in the box wants the keyboard, the case does not matter
    let f = app.section_point(app.clip().field_point());
    click(&mut app, f);
    assert!(app.keyboard_wanted());
    app.text_input("ПРИВЕТ");
    run(&mut app, 0.3, f);
    assert_eq!(app.clip().row_texts(), vec![("привет, мир".to_string(), false)]);
    app.text_input("яяя");
    run(&mut app, 0.3, f);
    assert_eq!(app.clip().row_count(), 0);
    // Esc clears the box, the second Esc lets go of the keyboard
    app.key_down(Key::Escape, Mods::default());
    assert!(app.keyboard_wanted());
    assert_eq!(app.clip().query(), "");
    app.key_down(Key::Escape, Mods::default());
    assert!(!app.keyboard_wanted());
    // the text of the search lives through a tab change, the keyboard does not
    click(&mut app, f);
    app.text_input("текст");
    let music = app.tab_point(0);
    click(&mut app, music);
    assert!(!app.keyboard_wanted());
    let p = app.tab_point(5);
    click(&mut app, p);
    run(&mut app, 0.8, p);
    assert_eq!(app.clip().query(), "текст");
    click(&mut app, f);
    assert!(app.keyboard_wanted());
    app.keyboard_lost();
    assert!(!app.keyboard_wanted(), "another program took the keyboard");
    click(&mut app, f);
    app.collapse();
    assert!(!app.keyboard_wanted());
}

#[test]
fn the_sites_tab_opens_sites_edits_the_list_and_asks_for_the_keyboard_only_with_its_dialog() {
    use crate::field::{Key, Mods};
    use crate::sitesview::SitesHit;
    let Some(f) = fonts() else { return };
    let mut app = App::new(f, 1.0, (0, 0, 1920, 1080));
    let pill = (960, 24);
    app.load_sites(Some("Почта\thttps://mail.example.org/\nНовости\thttps://news.example.org/\n"));
    assert_eq!(app.take_sites_save(), None, "loading is not a change");
    run(&mut app, 0.3, pill);
    click(&mut app, pill);
    app.backdrop_failed();
    run(&mut app, 1.0, pill);

    let p = app.tab_point(6);
    click(&mut app, p);
    assert_eq!(app.tab(), 6);
    run(&mut app, 0.8, p);
    // the pictures of the sites are asked for
    let mut hosts = app.take_icon_requests();
    hosts.sort();
    assert_eq!(hosts, vec!["mail.example.org".to_string(), "news.example.org".to_string()]);
    assert!(!app.keyboard_wanted(), "looking at the tab does not take the keyboard");
    app.set_icon("mail.example.org", Some((2, 2, vec![255; 16])));
    app.set_icon("news.example.org", None);

    // the edit mode: a click on a tile opens nothing, the "−" takes the tile away
    let e = app.section_point(app.sites().edit_point());
    click(&mut app, e);
    run(&mut app, 0.5, e);
    let t = app.section_point(app.sites().tile_point(0));
    click(&mut app, t);
    assert_eq!(app.take_open_url(), None);
    let d = app.section_point(app.sites().badge_point(1));
    click(&mut app, d);
    run(&mut app, 0.3, d);
    assert_eq!(app.sites().sites().len(), 1);
    assert_eq!(app.take_sites_save().unwrap(), "Почта\thttps://mail.example.org/\n");
    click(&mut app, e);

    // the dialog: it takes the keyboard, and everything outside of it only closes it
    let a = app.section_point(app.sites().add_point());
    click(&mut app, a);
    assert!(app.keyboard_wanted());
    app.text_input("плохой адрес");
    app.key_down(Key::Enter, Mods::default());
    assert!(app.sites().error().is_some());
    assert_eq!(app.take_sites_save(), None);
    let music = app.tab_point(0);
    click(&mut app, music);
    assert_eq!(app.tab(), 6, "the tabs are under the dim");
    assert!(!app.keyboard_wanted());
    run(&mut app, 0.4, music);

    // a good address: the site is added, the file written, the picture asked for, the keyboard let go
    click(&mut app, a);
    assert!(app.keyboard_wanted());
    app.text_input("Example.net/path");
    app.key_down(Key::Tab, Mods::default());
    app.text_input("Мой сайт");
    app.key_down(Key::Enter, Mods::default());
    assert!(!app.keyboard_wanted());
    assert_eq!(app.take_sites_save().unwrap(), "Почта\thttps://mail.example.org/\nМой сайт\thttps://example.net/path\n");
    assert_eq!(app.take_icon_requests(), vec!["example.net".to_string()]);
    run(&mut app, 0.5, a);

    // "Из буфера": the island asks the platform for the clipboard and puts the first word into the box
    let a = app.section_point(app.sites().add_point());
    click(&mut app, a);
    let pb = app.section_point(app.sites().dialog_point(SitesHit::Paste));
    click(&mut app, pb);
    assert!(app.take_paste_request());
    app.paste_text(Some("https://example.org/x  хвост"));
    assert_eq!(app.sites().url_text(), "https://example.org/x");
    // Ctrl+C in the box goes to the clipboard
    app.key_down(Key::SelectAll, Mods::default());
    app.key_down(Key::Copy, Mods::default());
    assert_eq!(app.take_clipboard().as_deref(), Some("https://example.org/x"));
    // another program took the keyboard: the box calms down, the dialog stays; Esc closes it
    app.keyboard_lost();
    assert!(app.sites().modal());
    app.key_down(Key::Escape, Mods::default());
    assert!(!app.sites().modal());

    // a click on a site opens it in the browser and closes the island
    run(&mut app, 0.5, a);
    let t = app.section_point(app.sites().tile_point(1));
    click(&mut app, t);
    assert_eq!(app.take_open_url().as_deref(), Some("https://example.net/path"));
    run(&mut app, 0.6, t);
    assert_eq!(app.phase(), Phase::Collapsed);
    // the dialog is not left open behind the island
    click(&mut app, pill);
    app.backdrop_failed();
    run(&mut app, 1.0, pill);
    assert_eq!(app.tab(), 6);
    assert!(!app.sites().modal() && !app.keyboard_wanted() && !app.sites().in_edit_mode());
    let a = app.section_point(app.sites().add_point());
    click(&mut app, a);
    assert!(app.keyboard_wanted());
    app.collapse();
    assert!(!app.keyboard_wanted());
}

#[test]
fn reminders_come_five_minutes_before_and_at_the_start() {
    use crate::calendar::{stamp, to_text, Now};
    let Some(f) = fonts() else { return };
    let mut app = App::new(f, 1.0, (0, 0, 1920, 1080));
    app.set_now(Now::new(2026, 12, 16, 21, 0, 0));
    app.load_todo("", &format!("{}\tСозвон\n", to_text(stamp(2026, 12, 16, 21, 10))));
    assert_eq!(app.take_beep(), None);
    app.set_now(Now::new(2026, 12, 16, 21, 4, 59));
    assert_eq!(app.take_beep(), None, "5 min 1 s to go is too early");
    app.set_now(Now::new(2026, 12, 16, 21, 5, 30));
    assert_eq!(app.take_beep(), Some(false));
    app.set_now(Now::new(2026, 12, 16, 21, 6, 30));
    assert_eq!(app.take_beep(), None, "said once");
    app.set_now(Now::new(2026, 12, 16, 21, 10, 0));
    assert_eq!(app.take_beep(), Some(true));
    app.set_now(Now::new(2026, 12, 16, 21, 10, 1));
    assert_eq!(app.take_beep(), None);
}

#[test]
fn the_weather_tab_asks_for_the_forecast_and_adds_and_removes_cities() {
    use crate::field::{Key, Mods};
    use crate::weather::{parse_open_meteo, tests::open_meteo_body, CityResult, Found, WxResult};
    let Some(f) = fonts() else { return };
    let mut app = App::new(f, 1.0, (0, 0, 1920, 1080));
    let pill = (960, 24);
    app.load_cities(None);
    assert!(app.take_weather_request().is_none(), "nothing is asked before the tab is looked at");
    run(&mut app, 0.3, pill);
    click(&mut app, pill);
    app.backdrop_failed();
    run(&mut app, 1.0, pill);

    let p = app.tab_point(2);
    click(&mut app, p);
    assert_eq!(app.tab(), 2);
    run(&mut app, 0.5, p);
    let req = app.take_weather_request().expect("the forecast of my place is asked for");
    assert!(req.auto);
    assert!(!app.keyboard_wanted());
    let fc = parse_open_meteo(&open_meteo_body(), &req.key, "Москва", 55.75, 37.62);
    app.weather_result(WxResult { seq: req.seq, key: req.key, forecast: fc });
    assert_eq!(app.weather().shown().unwrap().city, "Москва");
    run(&mut app, 1.0, p);

    // the search card: it takes the keyboard, asks after a pause, Enter adds the first found city
    let a = app.section_point(app.weather().add_point());
    click(&mut app, a);
    assert!(app.keyboard_wanted());
    app.text_input("Казань");
    run(&mut app, 0.6, a);
    let q = app.take_city_request().expect("the city is searched");
    assert_eq!(q.q, "Казань");
    app.cities_result(CityResult { id: q.id, ok: true, items: vec![Found { name: "Казань".into(), sub: "Татарстан, Россия".into(), lat: 55.79, lon: 49.12 }] });
    run(&mut app, 0.4, a);
    app.key_down(Key::Enter, Mods::default());
    assert!(!app.keyboard_wanted());
    assert_eq!(app.take_cities_save().unwrap(), "sel\t0\nКазань\t55.79\t49.12\n");
    let req = app.take_weather_request().expect("the forecast of the new city is asked for");
    assert!(!req.auto);
    assert_eq!(req.lat, Some(55.79));
    let fc = parse_open_meteo(&open_meteo_body(), &req.key, "Казань", 55.79, 49.12);
    app.weather_result(WxResult { seq: req.seq, key: req.key, forecast: fc });
    run(&mut app, 1.0, a);

    // the "×" of the chip takes the city away, my place is back
    let d = app.section_point(app.weather().del_point(0).unwrap());
    click(&mut app, d);
    assert_eq!(app.take_cities_save().unwrap(), "sel\t-1\n");
    assert!(app.weather().cities().is_empty());
    run(&mut app, 0.5, d);

    // closing the island closes the search card and lets the keyboard go
    let a = app.section_point(app.weather().add_point());
    click(&mut app, a);
    assert!(app.keyboard_wanted());
    app.collapse();
    assert!(!app.keyboard_wanted());
    run(&mut app, 0.8, pill);
    assert_eq!(app.phase(), Phase::Collapsed);
}

#[test]
fn the_look_tab_changes_the_island_at_once_and_is_remembered() {
    use crate::lookview::LookView;
    use crate::pill::{IdleText, MusicText};
    let Some(f) = fonts() else { return };
    let mut app = App::new(f, 1.0, (0, 0, 1920, 1080));
    let pill = (960, 24);
    app.load_look(|name| match name {
        "pillIdle" => Some("clock".to_string()),
        "glassAlpha" => Some("40".to_string()),
        _ => None,
    });
    assert_eq!(app.pill_options().idle_text, IdleText::Clock);
    assert!(app.take_look_save().is_none(), "reading the settings does not write them");
    run(&mut app, 0.3, pill);
    click(&mut app, pill);
    let req = app.take_backdrop_request().unwrap();
    let raw: Vec<u8> = (0..(req.w * req.h) as usize).flat_map(|i| [(i % 251) as u8, (i % 13) as u8 * 19, 180, 0]).collect();
    app.provide_backdrop(&raw, req.w as usize, req.h as usize);
    run(&mut app, 1.0, pill);

    let p = app.tab_point(8);
    click(&mut app, p);
    assert_eq!(app.tab(), 8);
    run(&mut app, 1.0, p);
    assert!(app.has_glass());

    let at = |app: &App, p: (f32, f32)| app.section_point(p);
    // a theme, a colour, a text of the pill: each is written at once
    let p = at(&app, LookView::theme_at(2));
    click(&mut app, p);
    assert_eq!(value(app.take_look_save(), "theme"), "ocean");
    let p = at(&app, LookView::dot_at(15));
    click(&mut app, p);
    assert_eq!(value(app.take_look_save(), "accent"), "10,132,255");
    let p = at(&app, app.look().music_at(2));
    click(&mut app, p);
    assert_eq!(app.pill_options().music_text, MusicText::Both);
    assert_eq!(value(app.take_look_save(), "pillMusic"), "both");

    // the refraction is dragged down to nothing: the glass is made again (frosted), the save comes with the release
    let a = at(&app, LookView::slider_at(1, 0.85));
    app.pointer_down(a.0, a.1);
    let b = at(&app, LookView::slider_at(1, 0.0));
    app.pointer_move(b.0 - 20, b.1);
    run(&mut app, 0.3, b);
    assert!(app.take_look_save().is_none());
    app.pointer_up(b.0 - 20, b.1);
    assert_eq!(value(app.take_look_save(), "glassRefract"), "0");
    assert!(app.has_glass());

    // the wheel over the transparency
    let p = at(&app, LookView::slider_at(0, 0.5));
    app.pointer_move(p.0, p.1);
    app.wheel(1.0);
    assert_eq!(value(app.take_look_save(), "glassAlpha"), "45");

    // glass off and on again while the panel is open
    let p = at(&app, LookView::switch_at());
    click(&mut app, p);
    assert_eq!(value(app.take_look_save(), "glass"), "0");
    run(&mut app, 0.6, p);
    click(&mut app, p);
    assert_eq!(value(app.take_look_save(), "glass"), "1");
    run(&mut app, 0.6, p);
    assert!(app.has_glass());

    // closing and opening again: the tab and the choices stay
    app.collapse();
    run(&mut app, 1.0, (0, 600));
    assert_eq!(app.phase(), Phase::Collapsed);
    click(&mut app, pill);
    app.backdrop_failed();
    run(&mut app, 1.0, pill);
    assert_eq!(app.tab(), 8);
    assert_eq!(app.look().look.theme, 2);
}

#[test]
fn the_droplet_is_dragged_along_the_bar_and_opens_the_tab_under_it() {
    // with glass at two sizes of the screen, and with the plain tabs
    for (scale, glass) in [(1.0f32, true), (1.5, true), (1.0, false)] {
        let Some(f) = fonts() else { return };
        let (w, h) = ((1920.0 * scale) as i32, (1080.0 * scale) as i32);
        let mut app = App::new(f, scale, (0, 0, w, h));
        if !glass {
            app.load_look(|name| (name == "glass").then(|| "0".to_string()));
        }
        let pill = (w / 2, (24.0 * scale) as i32);
        run(&mut app, 0.3, pill);
        click(&mut app, pill);
        match app.take_backdrop_request() {
            Some(req) => {
                let raw: Vec<u8> = (0..(req.w * req.h) as usize).flat_map(|i| [(i % 251) as u8, (i % 13) as u8 * 19, 180, 0]).collect();
                app.provide_backdrop(&raw, req.w as usize, req.h as usize);
            }
            None => app.backdrop_failed(),
        }
        run(&mut app, 1.0, pill);
        assert_eq!(app.phase(), Phase::Open);
        assert_eq!(app.has_glass(), glass);

        // held on one tab, moved along the bar, let go over another
        let drag = |app: &mut App, from: usize, to: (i32, i32)| {
            let a = app.tab_point(from);
            app.pointer_move(a.0, a.1);
            app.pointer_down(a.0, a.1);
            for k in 1..=12 {
                let p = (a.0 + (to.0 - a.0) * k / 12, a.1 + (to.1 - a.1) * k / 12);
                app.pointer_move(p.0, p.1);
                run(app, 1.0 / 60.0, p);
            }
            app.pointer_up(to.0, to.1);
            run(app, 1.2, to);
        };
        let to = app.tab_point(6);
        drag(&mut app, 1, to);
        assert_eq!(app.tab(), 6, "scale {scale}, glass {glass}");
        // let go far below the bar: the tab under the pointer's place along it
        let under = app.tab_point(2);
        drag(&mut app, 6, (under.0, under.1 + (300.0 * scale) as i32));
        assert_eq!(app.tab(), 2);
        // past the ends of the bar: the first and the last tab
        let last = app.tab_point(9);
        drag(&mut app, 2, (last.0 + (60.0 * scale) as i32, last.1));
        assert_eq!(app.tab(), 9);
        let first = app.tab_point(0);
        drag(&mut app, 9, (first.0 - (60.0 * scale) as i32, first.1));
        assert_eq!(app.tab(), 0);
        // a shaky click is still a click
        let p = app.tab_point(4);
        app.pointer_move(p.0, p.1);
        app.pointer_down(p.0, p.1);
        app.pointer_move(p.0 + 2, p.1 + 1);
        app.pointer_up(p.0 + 2, p.1 + 1);
        run(&mut app, 1.2, p);
        assert_eq!(app.tab(), 4);
        // closing right after a click, with the droplet still in the air
        let p = app.tab_point(8);
        click(&mut app, p);
        run(&mut app, 0.05, p);
        app.collapse();
        run(&mut app, 1.5, (0, 600));
        assert_eq!(app.phase(), Phase::Collapsed);
    }
}

fn value(pairs: Option<Vec<(&'static str, String)>>, name: &str) -> String {
    pairs.expect("the settings are written").into_iter().find(|p| p.0 == name).expect("the name").1
}

/// An island that is open on the tab "Ещё".
fn on_more() -> Option<(App, (i32, i32))> {
    let mut app = App::new(fonts()?, 1.0, (0, 0, 1920, 1080));
    let pill = (960, 24);
    run(&mut app, 0.3, pill);
    click(&mut app, pill);
    app.backdrop_failed();
    run(&mut app, 1.0, pill);
    let tab = app.tab_point(9);
    click(&mut app, tab);
    assert_eq!(app.tab(), 9);
    run(&mut app, 0.5, tab);
    Some((app, pill))
}

#[test]
fn a_timer_takes_over_the_panel_counts_and_ends() {
    let Some((mut app, pill)) = on_more() else { return };
    let p = app.section_point(app.more().point(MoreHit::Minute(0)));
    click(&mut app, p);
    assert!(app.timer().running());
    run(&mut app, 2.0, (0, 600));
    assert_eq!(app.phase(), Phase::Collapsed);
    assert_eq!(app.timer().secs(), Some(58));

    // the open panel shows the timer and no tabs
    click(&mut app, pill);
    app.backdrop_failed();
    run(&mut app, 1.0, pill);
    assert_eq!(app.phase(), Phase::Open);
    let tab = app.tab_point(1);
    click(&mut app, tab);
    assert_ne!(app.tab(), 1);
    let pause = app.section_point(app.timer_view().point(TimerHit::Pause));
    click(&mut app, pause);
    assert!(app.timer().paused());
    run(&mut app, 3.0, pause);
    let left = app.timer().secs();
    run(&mut app, 3.0, pause);
    assert_eq!(app.timer().secs(), left);
    let pause = app.section_point(app.timer_view().point(TimerHit::Pause));
    click(&mut app, pause);
    assert!(!app.timer().paused());

    // the time runs out: the panel closes, one sound, and the tab of before is back
    app.tick(100.0, Some(pill));
    assert!(!app.timer().running());
    assert_eq!(app.take_beep(), Some(false));
    run(&mut app, 2.0, (0, 600));
    assert_eq!((app.phase(), app.tab()), (Phase::Collapsed, 9));
}

#[test]
fn stopping_the_pomodoro_and_what_only_the_platform_can_do() {
    let Some((mut app, pill)) = on_more() else { return };
    let p = app.section_point(app.more().point(MoreHit::Pomo));
    click(&mut app, p);
    assert_eq!(app.timer().prefix(), "Фокус ");
    run(&mut app, 2.0, (0, 600));
    assert_eq!(app.next_tick_ms(), Some(100));
    click(&mut app, pill);
    app.backdrop_failed();
    run(&mut app, 1.0, pill);
    let stop = app.section_point(app.timer_view().point(TimerHit::Stop));
    click(&mut app, stop);
    assert!(!app.timer().running());
    run(&mut app, 2.0, (0, 600));
    assert_eq!((app.phase(), app.tab()), (Phase::Collapsed, 9));
    assert_eq!(app.next_tick_ms(), None);

    click(&mut app, pill);
    app.backdrop_failed();
    run(&mut app, 1.0, pill);
    for (hit, want) in [(MoreHit::Switch(0), Request::Autostart(true)), (MoreHit::Switch(3), Request::HideFull), (MoreHit::Hotkey(2), Request::Hotkey)] {
        let p = app.section_point(app.more().point(hit));
        click(&mut app, p);
        assert_eq!(app.take_requests(), vec![want]);
    }
    let p = app.section_point(app.more().point(MoreHit::Switch(1)));
    click(&mut app, p);
    assert!(!app.pill_options().equalizer);
    let saved = app.take_more_save().unwrap();
    assert!(saved.contains(&("eq", "0".to_string())) && saved.contains(&("hotkey", "Ctrl+Alt+Space".to_string())));
    let p = app.section_point(app.more().point(MoreHit::Backup));
    click(&mut app, p);
    assert_eq!(app.take_requests(), vec![Request::Backup]);
    run(&mut app, 2.0, (0, 600));
    assert_eq!(app.phase(), Phase::Collapsed);
}

#[test]
fn a_calendar_link_is_typed_and_its_events_reach_the_todo_tab() {
    let Some((mut app, pill)) = on_more() else { return };
    app.set_now(Now::new(2026, 12, 23, 10, 0, 0));
    let p = app.section_point(app.more().point(MoreHit::IcsBox));
    click(&mut app, p);
    assert!(app.keyboard_wanted());
    app.text_input("webcal://example.com/a.ics");
    app.key_down(Key::Enter, Mods::default());
    assert_eq!(app.take_requests(), vec![Request::Ics]);
    assert_eq!(app.prefs().ics_url, "https://example.com/a.ics");
    let event = |h: i64, name: &str, all_day: bool| IcsEvent { t: stamp(2026, 12, 23, h, 0), name: name.into(), all_day };
    app.ics_loaded(Some(vec![event(0, "Праздник", true), event(15, "Созвон", false)]));
    let tab = app.tab_point(1);
    click(&mut app, tab);
    assert_eq!(app.tab(), 1);
    assert!(!app.keyboard_wanted());
    run(&mut app, 1.0, pill);
    assert_eq!(app.todo().hero_lines(), ("Сегодня весь день".into(), "Праздник".into(), "Сегодня · весь день".into()));
    assert_eq!(app.todo().event_rows(), 1);
    // imported events are not written to the file of our own
    assert!(app.take_todo_save().map_or(true, |f| f.1.is_empty()));
}

/// An open panel with the pointer somewhere far from it, and the watch of the button and Esc already begun.
fn opened(app: &mut App) {
    run(app, 0.3, (960, 24));
    click(app, (960, 24));
    app.backdrop_failed();
    run(app, 1.0, (960, 24));
    assert_eq!(app.phase(), Phase::Open);
    assert!(!app.watch_input(false, false, false, 960, 24));
}

#[test]
fn the_panel_stays_open_when_the_pointer_goes_away() {
    let Some(f) = fonts() else { return };
    let mut app = App::new(f, 1.0, (0, 0, 1920, 1080));
    let away = (100, 900);
    run(&mut app, 0.3, away);
    app.toggle();
    app.backdrop_failed();
    run(&mut app, 4.0, away);
    assert_eq!(app.phase(), Phase::Open);
    // the pointer comes and goes: nothing closes
    run(&mut app, 0.3, (960, 200));
    app.pointer_leave();
    run(&mut app, 5.0, away);
    assert_eq!(app.phase(), Phase::Open);
    // the hotkey closes it
    app.toggle();
    run(&mut app, 1.0, away);
    assert_eq!(app.phase(), Phase::Collapsed);
}

#[test]
fn a_click_outside_closes_the_panel_and_a_drag_does_not() {
    let Some(f) = fonts() else { return };
    let mut app = App::new(f, 1.0, (0, 0, 1920, 1080));
    opened(&mut app);
    // a click on the panel: down and up, nothing happens
    assert!(!app.watch_input(true, false, false, 960, 300));
    assert!(!app.watch_input(false, false, false, 960, 300));
    // a file is dragged in from outside, a window is moved outside, something is dragged out of the panel
    assert!(!app.watch_input(true, false, false, 100, 900));
    assert!(!app.watch_input(false, false, false, 960, 300));
    assert!(!app.watch_input(true, false, false, 100, 900));
    assert!(!app.watch_input(false, false, false, 200, 900));
    assert!(!app.watch_input(true, false, false, 960, 300));
    assert!(!app.watch_input(false, false, false, 100, 900));
    assert_eq!(app.phase(), Phase::Open);
    // a click beside the panel (a hand that moves a little): closed on the release
    assert!(!app.watch_input(true, false, false, 100, 900));
    assert!(app.watch_input(false, false, false, 103, 902));
    assert_eq!(app.phase(), Phase::Closing);
    run(&mut app, 1.0, (100, 900));
    assert_eq!(app.phase(), Phase::Collapsed);
    // nothing to close any more
    assert!(!app.watch_input(true, false, false, 100, 900));
}

#[test]
fn a_click_too_quick_to_be_seen_held_still_closes() {
    let Some(f) = fonts() else { return };
    let mut app = App::new(f, 1.0, (0, 0, 1920, 1080));
    opened(&mut app);
    assert!(!app.watch_input(false, true, false, 960, 300));
    assert!(app.watch_input(false, true, false, 1700, 600));
}

#[test]
fn what_is_held_while_the_panel_opens_is_not_a_click_outside() {
    let Some(f) = fonts() else { return };
    let mut app = App::new(f, 1.0, (0, 0, 1920, 1080));
    run(&mut app, 0.3, (100, 900));
    // opened from the tray: the button is still down on the first look, and was pressed just before it
    app.show();
    app.backdrop_failed();
    run(&mut app, 0.1, (100, 900));
    assert!(!app.watch_input(true, true, true, 1800, 1060));
    assert!(!app.watch_input(false, false, true, 1800, 1060));
    assert_eq!(app.phase(), Phase::Opening);
    // the next click closes it, also while it is still opening
    assert!(!app.watch_input(true, false, false, 100, 900));
    assert!(app.watch_input(false, false, false, 100, 900));
}

#[test]
fn esc_closes_the_panel_but_not_the_press_that_a_text_box_takes() {
    let Some(f) = fonts() else { return };
    let mut app = App::new(f, 1.0, (0, 0, 1920, 1080));
    opened(&mut app);
    assert!(app.watch_input(false, false, true, 960, 300));
    assert_eq!(app.phase(), Phase::Closing);
    run(&mut app, 1.0, (960, 24));

    // the tab "Дела" with its box for a task: the keyboard is there
    opened(&mut app);
    let p = app.tab_point(1);
    click(&mut app, p);
    run(&mut app, 0.5, (960, 24));
    let t = app.section_point(crate::todoview::TodoView::td_field_point());
    click(&mut app, t);
    assert!(app.keyboard_wanted());
    app.text_input("а");
    // Esc clears the box: the key is seen before and after the box handles it
    assert!(!app.watch_input(false, false, true, 960, 300));
    app.key_down(Key::Escape, Mods::default());
    assert!(!app.watch_input(false, false, true, 960, 300));
    assert!(!app.watch_input(false, false, false, 960, 300));
    // the second Esc lets go of the keyboard; even if it is seen only afterwards the panel stays
    app.key_down(Key::Escape, Mods::default());
    assert!(!app.keyboard_wanted());
    assert!(!app.watch_input(false, false, true, 960, 300));
    assert!(!app.watch_input(false, false, true, 960, 300));
    assert!(!app.watch_input(false, false, false, 960, 300));
    assert_eq!(app.phase(), Phase::Open);
    // Esc again, now it is for the panel; while a button is held it ends a drag and not the panel
    assert!(!app.watch_input(true, false, false, 960, 300));
    assert!(!app.watch_input(true, false, true, 960, 300));
    assert!(!app.watch_input(false, false, false, 960, 300));
    assert!(app.watch_input(false, false, true, 960, 300));
}

#[test]
fn a_cover_from_the_internet_is_taken_only_for_the_track_that_plays() {
    use crate::media::{Cover, MediaState};
    let Some(f) = fonts() else { return };
    let mut app = App::new(f, 1.0, (0, 0, 1920, 1080));
    app.set_media(MediaState { active: true, title: "Песня".into(), artist: "Группа".into(), ..Default::default() });
    app.set_cover(None);
    let cover = || Cover { w: 2, h: 2, rgba: vec![200; 16] };
    app.set_net_cover("Другая", "Группа", cover());
    assert!(!app.has_cover());
    app.set_net_cover("Песня", "Группа", cover());
    assert!(app.has_cover());
}

#[test]
fn a_new_resolution_moves_the_island_to_the_new_middle() {
    let Some(f) = fonts() else { return };
    let mut app = App::new(f, 1.0, (0, 0, 1920, 1080));
    opened(&mut app);
    assert_eq!(app.top_point().0, 960);
    // the point the platform looks at is on the island
    let (x, y) = app.top_point();
    assert!(!app.watch_input(true, false, false, x, y));
    assert!(!app.watch_input(false, false, false, x, y));
    assert_eq!(app.phase(), Phase::Open);
    app.set_screen((0, 0, 1280, 720));
    assert_eq!(app.top_point().0, 640);
    run(&mut app, 1.0, (100, 600));
    assert_eq!(app.phase(), Phase::Collapsed);
    assert_eq!(app.top_point().0, 640);
}

/// A live picture of one colour, of the part of the screen the island asks for.
fn flat_live(app: &App, rgb: [u8; 3]) -> LivePic {
    let (x, y, w, h) = app.live_area().expect("the glass is on");
    let bgra = [rgb[2], rgb[1], rgb[0], 255].iter().copied().cycle().take((w * h * 4) as usize).collect();
    LivePic { x, y, w: w as usize, h: h as usize, bgra }
}

/// Red, green and blue of the frame at a point of the screen.
fn seen(app: &mut App, p: (i32, i32)) -> [u8; 3] {
    let f = app.render();
    let o = (((p.1 - f.y) * f.w as i32 + p.0 - f.x) * 4) as usize;
    [f.bgra[o + 2], f.bgra[o + 1], f.bgra[o]]
}

#[test]
fn live_pictures_show_through_the_pill_and_open_the_panel() {
    let Some(f) = fonts() else { return };
    let mut app = App::new(f, 1.0, (0, 0, 1920, 1080));
    let (pill, away) = ((960, 24), (100, 900));
    // the pill is watched with a little room around it
    let (x, y, w, h) = app.live_area().unwrap();
    assert!(x < 900 && x + w > 1020 && y == 0 && h >= 44 && w < 400 && h < 100, "{x} {y} {w} {h}");
    for rgb in [[220u8, 30, 30], [30, 30, 220]] {
        let pic = flat_live(&app, rgb);
        app.provide_live(pic);
        run(&mut app, 0.6, away);
        let c = seen(&mut app, pill);
        let (main, other) = if rgb[0] > 100 { (c[0], c[2]) } else { (c[2], c[0]) };
        assert!(main > 90 && main > other.saturating_add(50), "{rgb:?} {c:?}");
    }
    // a click: the live picture of the place of the panel opens it, no still picture is waited for
    click(&mut app, pill);
    assert!(app.take_backdrop_request().is_some());
    let (_, _, w, h) = app.live_area().unwrap();
    assert!(w >= 660 && h >= 520, "{w} {h}");
    let pic = flat_live(&app, [30, 200, 30]);
    app.provide_live(pic);
    assert_eq!(app.phase(), Phase::Opening);
    run(&mut app, 1.5, pill);
    assert_eq!(app.phase(), Phase::Open);
    let c = seen(&mut app, (960 - 320, 300));
    assert!(c[1] > c[0].saturating_add(30) && c[1] > c[2].saturating_add(30), "{c:?}");
    // what moves under the open panel is seen at once
    let pic = flat_live(&app, [200, 30, 200]);
    app.provide_live(pic);
    run(&mut app, 0.2, pill);
    let c = seen(&mut app, (960 - 320, 300));
    assert!(c[0] > c[1].saturating_add(30) && c[2] > c[1].saturating_add(30), "{c:?}");
    // with the glass off nothing is watched and a late picture is dropped
    app.collapse();
    run(&mut app, 2.0, away);
    let late = flat_live(&app, [220, 30, 30]);
    app.load_look(|n| (n == "glass").then(|| "0".to_string()));
    assert_eq!(app.live_area(), None);
    app.provide_live(late);
    run(&mut app, 0.5, away);
    let c = seen(&mut app, pill);
    assert!(c.iter().all(|v| *v < 60), "{c:?}");
}

#[test]
fn a_tab_opens_the_moment_the_button_goes_down_also_beside_its_name_and_while_opening() {
    let Some(f) = fonts() else { return };
    let mut app = App::new(f, 1.0, (0, 0, 1920, 1080));
    let pill = (960, 24);
    run(&mut app, 0.3, pill);
    click(&mut app, pill);
    app.backdrop_failed();
    // the panel is still on its way down: a click on a tab counts already
    run(&mut app, 0.45, pill);
    assert_eq!(app.phase(), Phase::Opening);
    let p = app.tab_point(3);
    click(&mut app, p);
    assert_eq!(app.tab(), 3);
    run(&mut app, 1.0, p);
    assert_eq!((app.phase(), app.tab()), (Phase::Open, 3));
    // pressed and not yet let go: the tab is open already
    let p = app.tab_point(1);
    app.pointer_down(p.0, p.1);
    assert_eq!(app.tab(), 1);
    app.pointer_up(p.0, p.1);
    assert_eq!(app.tab(), 1);
    // no dead strip between two names, and a little above and below the bar counts too
    let (a, b, away) = (app.tab_point(2), app.tab_point(3), app.tab_point(0));
    for x in a.0..=b.0 {
        click(&mut app, away);
        click(&mut app, (x, a.1));
        assert!(app.tab() == 2 || app.tab() == 3, "x {x}: tab {}", app.tab());
    }
    for (i, dy) in [(5, -20), (6, 20)] {
        let p = app.tab_point(i);
        click(&mut app, (p.0, p.1 + dy));
        assert_eq!(app.tab(), i, "dy {dy}");
    }
}

#[test]
fn while_tabs_change_the_old_contents_fade_out_and_a_new_live_picture_waits() {
    let Some(f) = fonts() else { return };
    let mut app = App::new(f, 1.0, (0, 0, 1920, 1080));
    let pill = (960, 24);
    let pic = flat_live(&app, [30, 200, 30]);
    app.provide_live(pic);
    run(&mut app, 0.3, pill);
    click(&mut app, pill);
    assert!(app.take_backdrop_request().is_some());
    let pic = flat_live(&app, [30, 200, 30]);
    app.provide_live(pic);
    run(&mut app, 1.5, pill);
    assert_eq!((app.phase(), app.changing()), (Phase::Open, (false, false)));
    let spot = (960 - 320, 300);

    let p = app.tab_point(3);
    click(&mut app, p);
    assert_eq!(app.changing(), (true, false), "the music leaves, it does not vanish");
    run(&mut app, 0.05, p);
    // a picture taken now is kept back: the glass of the whole panel would take the time of several frames
    let pic = flat_live(&app, [200, 30, 200]);
    app.provide_live(pic);
    assert!(app.changing().1);
    let c = seen(&mut app, spot);
    assert!(c[1] > c[0].saturating_add(30), "{c:?}");
    // the change is over: nothing of the old tab is left, the picture is taken
    run(&mut app, 1.2, p);
    assert_eq!(app.changing(), (false, false));
    let c = seen(&mut app, spot);
    assert!(c[0] > c[1].saturating_add(30) && c[2] > c[1].saturating_add(30), "{c:?}");
    // with nothing changing a picture is shown at once
    let pic = flat_live(&app, [30, 30, 210]);
    app.provide_live(pic);
    assert!(!app.changing().1);
}

#[test]
fn the_closed_pill_can_have_a_colour_of_its_own() {
    let Some(f) = fonts() else { return };
    let mut app = App::new(f, 1.0, (0, 0, 1920, 1080));
    let (pill, away, spot) = ((960, 24), (100, 900), (915, 24));
    // white and solid, with the clock on it, over something dark
    app.load_look(|n| match n {
        "pillOwn" => Some("1".into()),
        "pillColor" => Some("white".into()),
        "pillAlpha" => Some("0".into()),
        "pillIdle" => Some("clock".into()),
        _ => None,
    });
    let pic = flat_live(&app, [10, 10, 10]);
    app.provide_live(pic);
    run(&mut app, 1.0, away);
    let c = seen(&mut app, spot);
    assert!(c.iter().all(|v| *v > 225), "{c:?}");
    // the letters are dark on it
    let frame = app.render();
    let darkest = (940..980).flat_map(|x| (16..33).map(move |y| (x, y))).map(|(x, y)| frame.bgra[(((y - frame.y) * frame.w as i32 + x - frame.x) * 4 + 1) as usize]).min().unwrap();
    assert!(darkest < 110, "{darkest}");

    // the open panel keeps the look of the panel, the pill has its own again after it
    click(&mut app, pill);
    let _ = app.take_backdrop_request();
    let pic = flat_live(&app, [10, 10, 10]);
    app.provide_live(pic);
    run(&mut app, 1.5, pill);
    assert_eq!(app.phase(), Phase::Open);
    let c = seen(&mut app, (960 - 320, 300));
    assert!(c.iter().all(|v| *v < 90), "{c:?}");
    app.collapse();
    run(&mut app, 2.0, away);
    let c = seen(&mut app, spot);
    assert!(c.iter().all(|v| *v > 225), "{c:?}");

    // nothing set: it follows the panel, dark over a dark screen
    app.load_look(|_| None);
    run(&mut app, 0.8, away);
    let c = seen(&mut app, spot);
    assert!(c.iter().all(|v| *v < 90), "{c:?}");
}

#[test]
fn the_still_grab_stands_in_when_no_live_picture_of_the_panel_comes() {
    let Some(f) = fonts() else { return };
    let mut app = App::new(f, 1.0, (0, 0, 1920, 1080));
    let pill = (960, 24);
    let pic = flat_live(&app, [220, 30, 30]);
    app.provide_live(pic);
    run(&mut app, 0.3, pill);
    click(&mut app, pill);
    let req = app.take_backdrop_request().unwrap();
    // no good picture from the magnifier: the screen is grabbed without it (no alpha in such a grab)
    let raw: Vec<u8> = [30u8, 200, 30, 0].repeat((req.w * req.h) as usize);
    app.provide_backdrop(&raw, req.w as usize, req.h as usize);
    assert_eq!(app.phase(), Phase::Opening);
    run(&mut app, 1.5, pill);
    let c = seen(&mut app, (960 - 320, 300));
    assert!(c[1] > c[0].saturating_add(30) && c[1] > c[2].saturating_add(30), "the glass is made of the grab, not of the pill's picture: {c:?}");
}

/// Real files for the shelf (it only takes files that are there).
fn shelf_files(name: &str, n: usize) -> (std::path::PathBuf, Vec<String>) {
    let d = std::env::temp_dir().join(format!("di-ui-shelf-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    let v = (0..n)
        .map(|i| {
            let p = d.join(format!("отчёт {i}.txt"));
            std::fs::write(&p, "x").unwrap();
            p.to_string_lossy().into_owned()
        })
        .collect();
    (d, v)
}

#[test]
fn a_long_line_beside_the_check_mark_widens_the_pill() {
    let Some(f) = fonts() else { return };
    let mut app = App::new(f, 1.0, (0, 0, 1920, 1080));
    let away = (100, 900);
    run(&mut app, 0.6, away);
    app.flash_done("Готово", 2.4);
    run(&mut app, 0.8, away);
    let usual = app.render().w;
    app.flash_done("На полке: фото из отпуска на мо…", 2.4);
    run(&mut app, 0.8, away);
    assert!(app.render().w > usual, "{usual} -> {}", app.render().w);
}

#[test]
fn files_dropped_on_the_closed_island_wait_on_the_shelf() {
    let Some(f) = fonts() else { return };
    let mut app = App::new(f, 1.0, (0, 0, 1920, 1080));
    let (pill, away) = ((960, 24), (100, 900));
    let (d, files) = shelf_files("closed", 3);
    run(&mut app, 0.6, away);
    let rest = app.render().w;
    // over the pill: it swells as under the pointer
    app.drag_over(pill.0, pill.1);
    run(&mut app, 0.6, away);
    assert!(app.render().w > rest, "{rest} -> {}", app.render().w);
    app.drag_leave();
    run(&mut app, 0.8, away);
    assert_eq!(app.render().w, rest);

    app.drag_over(pill.0, pill.1);
    app.drop_files(&files);
    assert_eq!(app.phase(), Phase::Collapsed, "a drop on the pill opens nothing");
    assert_eq!(app.take_shelf_save().unwrap().lines().next().unwrap(), files[2]);
    let mut asked = app.take_pic_requests();
    asked.sort();
    assert_eq!(asked, files);
    run(&mut app, 0.6, away);
    assert!(app.render().w > rest + 40, "the pill says what came");

    // the tab shows them; a click on a tile opens the file and closes the island
    click(&mut app, pill);
    app.backdrop_failed();
    run(&mut app, 1.0, pill);
    let p = app.tab_point(7);
    click(&mut app, p);
    assert_eq!(app.tab(), 7);
    run(&mut app, 1.0, p);
    assert_eq!(app.shelf().len(), 3);
    let t = app.section_point(app.shelf().tile_point(1));
    click(&mut app, t);
    assert_eq!(app.take_open_path().as_deref(), Some(files[1].as_str()));
    assert_eq!(app.take_shelf_save(), None);
    assert_eq!(app.phase(), Phase::Closing);
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn a_tile_is_pulled_out_of_the_island_and_files_dropped_on_the_panel_show_the_shelf() {
    let Some(f) = fonts() else { return };
    let mut app = App::new(f, 1.0, (0, 0, 1920, 1080));
    let (pill, away) = ((960, 24), (100, 900));
    let (d, files) = shelf_files("open", 2);
    run(&mut app, 0.3, away);
    click(&mut app, pill);
    app.backdrop_failed();
    run(&mut app, 1.0, pill);
    assert_eq!((app.phase(), app.tab()), (Phase::Open, 0));

    // files come from another window: the panel does not close under them, and shows the shelf when they are dropped
    let zone = app.section_point(crate::shelfview::ShelfView::zone_point());
    app.pointer_leave();
    app.drag_over(zone.0, zone.1);
    run(&mut app, 3.0, away);
    assert_eq!(app.phase(), Phase::Open);
    app.drop_files(&files[..1]);
    assert_eq!(app.tab(), 7);
    run(&mut app, 2.0, away);
    assert_eq!(app.phase(), Phase::Open, "it waits for the pointer after a drop");
    app.drop_files(&files[1..]);
    run(&mut app, 0.6, zone);
    assert_eq!(app.shelf().files(), [files[1].as_str(), files[0].as_str()]);

    // pulled a little: still a click; pulled further: the file goes with the pointer, the panel stays
    let t = app.section_point(app.shelf().tile_point(0));
    app.pointer_down(t.0, t.1);
    app.pointer_move(t.0 + 5, t.1 + 5);
    assert_eq!(app.take_drag_out(), None);
    app.pointer_move(t.0 + 9, t.1);
    assert_eq!(app.take_drag_out().as_deref(), Some(files[1].as_str()));
    // the drag of the system swallows the rest: nothing opens, the island stays while it goes on
    app.drag_over(t.0, t.1);
    app.pointer_up(t.0 + 9, t.1);
    assert_eq!(app.take_open_path(), None);
    app.pointer_leave();
    run(&mut app, 3.0, away);
    assert_eq!(app.phase(), Phase::Open);
    // another window took the file: the island closes
    app.dragged_out(true);
    run(&mut app, 0.4, away);
    assert!(matches!(app.phase(), Phase::Closing | Phase::Collapsed));
    run(&mut app, 1.0, away);
    assert_eq!(app.phase(), Phase::Collapsed);
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn the_buttons_of_the_screen_close_the_island_and_a_screenshot_lands_on_the_shelf() {
    use crate::shelfview::{ScreenAct, ShelfView};
    let Some(f) = fonts() else { return };
    let mut app = App::new(f, 1.0, (0, 0, 1920, 1080));
    let (pill, away) = ((960, 24), (100, 900));
    let (d, files) = shelf_files("screen", 1);
    run(&mut app, 0.3, away);
    for act in [ScreenAct::Shot, ScreenAct::Area, ScreenAct::Record] {
        click(&mut app, pill);
        app.backdrop_failed();
        run(&mut app, 1.0, pill);
        if app.tab() != 7 {
            let p = app.tab_point(7);
            click(&mut app, p);
        }
        run(&mut app, 0.6, pill);
        let b = app.section_point(ShelfView::screen_point(act));
        click(&mut app, b);
        assert_eq!(app.take_screen_request(), Some(act));
        assert_eq!(app.phase(), Phase::Closing);
        run(&mut app, 1.0, away);
        assert_eq!(app.phase(), Phase::Collapsed);
    }
    let rest = app.render().w;
    app.screenshot_done(Some(&files[0]), true);
    assert_eq!(app.take_shelf_save().unwrap(), format!("{}\n", files[0]));
    assert_eq!(app.take_beep(), Some(false));
    run(&mut app, 0.6, away);
    assert!(app.render().w > rest + 40, "the pill says it is done");
    let _ = std::fs::remove_dir_all(d);
}
