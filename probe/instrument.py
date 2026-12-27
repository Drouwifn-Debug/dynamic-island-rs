"""For the probe only: the program writes to its log every press and release of the mouse it handles."""
import sys

path = sys.argv[1]
src = open(path, encoding="utf-8").read()
for name, what in (("pointer_down", "down"), ("pointer_up", "up")):
    call = f"st.app.{name}(x, y);"
    assert src.count(call) == 1, f"{path}: {call}"
    src = src.replace(call, f'let before = st.app.tab();\n            {call}\n            probe_click("{what}", before, st.app.tab());')
# PROBE_SLOW: every frame costs 20 ms more, as on a slow computer or a screen that redraws very often
head = "unsafe fn frame(st: &mut State) {"
assert src.count(head) == 1, f"{path}: {head}"
src = src.replace(head, head + '\n    if std::env::var_os("PROBE_SLOW").is_some() {\n        std::thread::sleep(Duration::from_millis(20));\n    }')
src += '''
/// Which click this was (the number comes with the input), what it did and how long its message had waited.
fn probe_click(what: &str, before: usize, after: usize) {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetTickCount() -> u32;
    }
    #[link(name = "user32")]
    extern "system" {
        fn GetMessageTime() -> i32;
        fn GetMessageExtraInfo() -> isize;
    }
    let (id, waited) = unsafe { (GetMessageExtraInfo(), GetTickCount().wrapping_sub(GetMessageTime() as u32)) };
    log(&format!("probe {what} #{id}: tab {before} -> {after}, waited {waited} ms"));
}
'''
open(path, "w", encoding="utf-8", newline="").write(src)
