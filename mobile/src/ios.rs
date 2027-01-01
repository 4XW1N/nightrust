//! What the Swift side calls, as declared in ios/nightrust.h. Every call comes from the main thread.
//! Texts and lists that are handed out stay valid until the next call that hands out the same kind.
use super::*;
use player::Access;
use std::ffi::{CStr, CString, c_char};

/// Writes the width at size 1, then the UTF-16 length and offset of each character, and says how many numbers.
type Measure = extern "C" fn(text: *const u8, bytes: usize, face: i32, out: *mut f32, room: usize) -> usize;

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Four {
    a: f32,
    b: f32,
    c: f32,
    d: f32,
}

thread_local! {
    static TEXT: RefCell<CString> = RefCell::default();
    static LIST: RefCell<Vec<i32>> = const { RefCell::new(vec![]) };
}

fn say(s: String) -> *const c_char {
    // A zero inside would end the text early.
    let s = CString::new(s.replace('\0', "")).unwrap_or_default();
    TEXT.with_borrow_mut(|t| {
        *t = s;
        t.as_ptr()
    })
}
fn list(v: Vec<i32>, count: *mut usize) -> *const i32 {
    unsafe { *count = v.len() };
    LIST.with_borrow_mut(|l| {
        *l = v;
        l.as_ptr()
    })
}
fn read(s: *const c_char) -> String {
    if s.is_null() { String::new() } else { unsafe { CStr::from_ptr(s) }.to_string_lossy().into_owned() }
}
fn two(v: Option<[f32; 2]>) -> Four {
    let [a, b] = v.unwrap_or_default();
    Four { a, b, ..Default::default() }
}

#[unsafe(no_mangle)]
pub extern "C" fn nr_start(folder: *const c_char, measure: Measure) {
    if PLAYER.with_borrow(|p| p.is_some()) {
        return;
    }
    // The shared settings and lyrics cache look here for their folder.
    unsafe { std::env::set_var("APPDATA", read(folder)) };
    let measure = move |s: &str, face: painter::Face| -> Vec<f32> {
        // No text has more characters than bytes.
        let mut v = vec![0.0; 1 + 2 * s.len()];
        let n = measure(s.as_ptr(), s.len(), face as i32, v.as_mut_ptr(), v.len());
        v.truncate(n);
        v
    };
    PLAYER.set(Some(Player::new(Box::new(measure))));
}

/// 3 shows the song, anything else the start screen.
#[unsafe(no_mangle)]
pub extern "C" fn nr_access(access: i32) {
    with(|p| p.set_access(if access == 3 { Access::Own } else { Access::Nothing }));
}
/// Width of the settings that always stand at the right of a wide window; 0 for none.
#[unsafe(no_mangle)]
pub extern "C" fn nr_column(width: f32) {
    with(|p| p.shell.column = width);
}
/// What of that width is taken now.
#[unsafe(no_mangle)]
pub extern "C" fn nr_beside() -> f32 {
    with(|p| p.beside()).unwrap_or(0.0)
}
/// [moving, era, number of texts, drawing...]
#[unsafe(no_mangle)]
pub extern "C" fn nr_frame(w: f32, h: f32, count: *mut usize) -> *const i32 {
    let out = with(|p| {
        let moving = p.frame(w, h, 0.0, false);
        let mut v = vec![moving as i32, p.p.era, p.p.texts.len() as i32];
        v.extend(&p.p.out);
        v
    });
    list(out.unwrap_or_else(|| vec![0; 3]), count)
}
#[unsafe(no_mangle)]
pub extern "C" fn nr_text(i: i32) -> *const c_char {
    say(with(|p| p.p.texts.get(i as usize).cloned()).flatten().unwrap_or_default())
}
/// The pixels, and how many are in a row; 0 when the picture is gone.
#[unsafe(no_mangle)]
pub extern "C" fn nr_picture(id: i32, across: *mut i32, count: *mut usize) -> *const i32 {
    let (w, px) = with(|p| p.pixels(id)).flatten().map_or((0, vec![]), |(w, px)| (w as i32, px));
    unsafe { *across = w };
    list(px, count)
}
#[unsafe(no_mangle)]
pub extern "C" fn nr_tap(x: f32, y: f32) -> Four {
    two(with(|p| p.tap(x, y).code()))
}
#[unsafe(no_mangle)]
pub extern "C" fn nr_back() -> Four {
    two(with(|p| p.back().code()))
}
#[unsafe(no_mangle)]
pub extern "C" fn nr_introduce() {
    with(|p| p.introduce());
}
#[unsafe(no_mangle)]
pub extern "C" fn nr_edges(top: f32, bottom: f32) {
    with(|p| p.shell.edges = (top, bottom));
}
/// Heights at the top and the bottom between which the page shows.
#[unsafe(no_mangle)]
pub extern "C" fn nr_hole() -> Four {
    two(with(|p| p.hole()))
}
#[unsafe(no_mangle)]
pub extern "C" fn nr_through(x: f32, y: f32) -> bool {
    with(|p| p.through(x, y)).unwrap_or(false)
}
#[unsafe(no_mangle)]
pub extern "C" fn nr_page(key: *const c_char) -> *const c_char {
    say(player_page(&read(key)))
}
#[unsafe(no_mangle)]
pub extern "C" fn nr_spotify(key: *const c_char) -> *const c_char {
    say(spotify_script(&read(key)))
}
#[unsafe(no_mangle)]
pub extern "C" fn nr_heard(json: *const c_char) {
    let json = read(json);
    with(|p| p.music.receive(&json));
}
#[unsafe(no_mangle)]
pub extern "C" fn nr_script() -> *const c_char {
    say(with(script).unwrap_or_default())
}
#[unsafe(no_mangle)]
pub extern "C" fn nr_stopped() {
    with(|p| p.music.stopped());
}
#[unsafe(no_mangle)]
pub extern "C" fn nr_wanted() -> i32 {
    with(|p| wanted(p)).unwrap_or(-1)
}
#[unsafe(no_mangle)]
pub extern "C" fn nr_has_song() -> bool {
    with(|p| p.music.song().is_some()).unwrap_or(false)
}
#[unsafe(no_mangle)]
pub extern "C" fn nr_playing() -> bool {
    with(|p| p.music.playing).unwrap_or(false)
}
/// The music is to play, whether or not it does right now.
#[unsafe(no_mangle)]
pub extern "C" fn nr_meant() -> bool {
    with(|p| p.music.meant()).unwrap_or(false)
}
#[unsafe(no_mangle)]
pub extern "C" fn nr_command(what: i32) {
    with(|p| command(p, what));
}
#[unsafe(no_mangle)]
pub extern "C" fn nr_seek(to: f32) {
    with(|p| p.music.seek(to));
}
#[unsafe(no_mangle)]
pub extern "C" fn nr_now() -> *const c_char {
    say(with(|p| now(p)).flatten().unwrap_or_default())
}
#[unsafe(no_mangle)]
pub extern "C" fn nr_clock(time: *const c_char, date: *const c_char) {
    let (time, date) = (read(time), read(date));
    with(|p| p.set_clock(time, date));
}
#[unsafe(no_mangle)]
pub extern "C" fn nr_full(on: bool) {
    with(|p| p.set_night(on));
}
#[unsafe(no_mangle)]
pub extern "C" fn nr_search(text: *const c_char) {
    let text = read(text);
    with(|p| p.search_for(&text));
}
#[unsafe(no_mangle)]
pub extern "C" fn nr_field() -> Four {
    with(|p| p.field()).map_or(Four::default(), |r| Four { a: r.x, b: r.y, c: r.w, d: r.h })
}
/// Colours of the field while typing: 0 text, 1 hint, 2 ground.
#[unsafe(no_mangle)]
pub extern "C" fn nr_look(which: i32) -> i32 {
    with(|p| p.field_look()).and_then(|v| v.get(which as usize).copied()).unwrap_or(-1)
}
#[unsafe(no_mangle)]
pub extern "C" fn nr_signing() -> bool {
    with(|p| p.signing).unwrap_or(false)
}
#[unsafe(no_mangle)]
pub extern "C" fn nr_set_signing(on: bool) {
    with(|p| p.signing = on);
}
#[unsafe(no_mangle)]
pub extern "C" fn nr_press(x: f32, y: f32) -> bool {
    with(|p| p.press(x, y)).unwrap_or(false)
}
#[unsafe(no_mangle)]
pub extern "C" fn nr_hold(x: f32, y: f32) -> bool {
    with(|p| p.hold(x, y)).unwrap_or(false)
}
#[unsafe(no_mangle)]
pub extern "C" fn nr_drag(x: f32, y: f32) -> bool {
    with(|p| p.drag(x, y)).unwrap_or(false)
}
/// Not a number when the system took the touch away.
#[unsafe(no_mangle)]
pub extern "C" fn nr_release(vx: f32, vy: f32) -> Four {
    two(with(|p| p.release(vx, vy).code()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_header_for_swift_names_every_call() {
        let calls = |s: &str, before: &str| -> std::collections::BTreeSet<String> {
            s.match_indices("nr_").filter(|(i, _)| s[..*i].ends_with(before)).map(|(i, _)| s[i..].split('(').next().unwrap().to_string()).collect()
        };
        let ours = calls(include_str!("ios.rs"), "pub extern \"C\" fn ");
        let header = include_str!("../ios/nightrust.h");
        assert_eq!(ours.len(), 36);
        for c in &ours {
            assert!(header.contains(&format!("{c}(")), "{c} is missing");
        }
        assert_eq!(header.matches("nr_").count(), ours.len());
    }

    #[test]
    fn texts_are_handed_over_whole() {
        let s = |p: *const c_char| read(p);
        assert_eq!(s(say("a\0é 日本".into())), "aé 日本");
        assert_eq!(read(std::ptr::null()), "");
        let key = CString::new("k2").unwrap();
        assert!(s(nr_page(key.as_ptr())).contains("host.say('k2'"));
        // Nothing breaks before the start.
        let mut n = 0;
        nr_frame(100.0, 200.0, &mut n);
        assert_eq!((n, nr_wanted(), nr_has_song()), (3, -1, false));
    }
}
