//! What the Java side calls, by the names in Native.java.
use super::*;
use jni::JNIEnv;
use jni::objects::{GlobalRef, JClass, JFloatArray, JIntArray, JObject, JString, JValue};
use jni::sys::{jboolean, jfloat, jfloatArray, jint, jintArray, jstring};
use player::Access;

fn string(env: &mut JNIEnv, s: &JString) -> String {
    if s.is_null() { String::new() } else { env.get_string(s).map(Into::into).unwrap_or_default() }
}

fn ints(env: &mut JNIEnv, v: &[i32]) -> jintArray {
    let Ok(a) = env.new_int_array(v.len() as i32) else { return std::ptr::null_mut() };
    let _ = env.set_int_array_region(&a, 0, v);
    a.into_raw()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_nightrust_player_Native_start(mut env: JNIEnv, class: JClass, folder: JString) {
    if PLAYER.with_borrow(|p| p.is_some()) {
        return;
    }
    let folder = string(&mut env, &folder);
    // The shared settings and lyrics cache look here for their folder.
    unsafe { std::env::set_var("APPDATA", folder) };
    let (Ok(vm), Ok(class)) = (env.get_java_vm(), env.new_global_ref(class)) else { return };
    let measure = move |s: &str, face: painter::Face| -> Vec<f32> {
        let ask = |env: &mut JNIEnv, class: &GlobalRef| -> jni::errors::Result<Vec<f32>> {
            // Drawing can measure many texts in one call from Java; free each one right away.
            env.with_local_frame(8, |env| {
                let s = JObject::from(env.new_string(s)?);
                let class: &JClass = class.as_obj().into();
                let args = [JValue::Object(&s), JValue::Int(face as i32)];
                let a = JFloatArray::from(env.call_static_method(class, "measure", "(Ljava/lang/String;I)[F", &args)?.l()?);
                let mut v = vec![0.0; env.get_array_length(&a)? as usize];
                env.get_float_array_region(&a, 0, &mut v)?;
                Ok(v)
            })
        };
        vm.get_env().ok().and_then(|mut env| ask(&mut env, &class).ok()).unwrap_or_default()
    };
    update::tidy();
    PLAYER.set(Some(Player::new(Box::new(measure))));
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_nightrust_player_Native_access(_: JNIEnv, _: JClass, access: jint) {
    let a = match access {
        0 => Access::Denied,
        2 => Access::Spotify,
        3 => Access::Own,
        _ => Access::Nothing,
    };
    with(|p| p.set_access(a));
}

#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub extern "system" fn Java_com_nightrust_player_Native_track(
    mut env: JNIEnv,
    _: JClass,
    title: JString,
    artist: JString,
    album: JString,
    duration: jfloat,
    pixels: JIntArray,
    width: jint,
) {
    let track = lyrics::Track {
        title: string(&mut env, &title),
        artist: string(&mut env, &artist),
        album: string(&mut env, &album),
        duration,
    };
    let mut cover = None;
    if !pixels.is_null() && width > 0 {
        let mut px = vec![0; env.get_array_length(&pixels).unwrap_or(0) as usize];
        if env.get_int_array_region(&pixels, 0, &mut px).is_ok() {
            cover = media::Cover::from_argb(width as u32, px.len() as u32 / width as u32, &px);
        }
    }
    with(|p| p.set_track(track, cover));
}

/// [moving, era, number of texts, drawing...]
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_nightrust_player_Native_frame(
    mut env: JNIEnv,
    _: JClass,
    w: jfloat,
    h: jfloat,
    t: jfloat,
    playing: jboolean,
) -> jintArray {
    let out = with(|p| {
        let moving = p.frame(w, h, t, playing != 0);
        let mut v = vec![moving as i32, p.p.era, p.p.texts.len() as i32];
        v.extend(&p.p.out);
        v
    });
    ints(&mut env, &out.unwrap_or_else(|| vec![0; 3]))
}

/// Like `frame`, for the picture over other apps.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_nightrust_player_Native_over(
    mut env: JNIEnv,
    _: JClass,
    w: jfloat,
    h: jfloat,
    t: jfloat,
    playing: jboolean,
    own: jboolean,
) -> jintArray {
    let out = with(|p| {
        let moving = p.over(w, h, t, playing != 0, own != 0);
        let mut v = vec![moving as i32, p.p.era, p.p.texts.len() as i32];
        v.extend(&p.p.out);
        v
    });
    ints(&mut env, &out.unwrap_or_else(|| vec![0; 3]))
}
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_nightrust_player_Native_overApps(_: JNIEnv, _: JClass) -> jboolean {
    with(|p| p.over_apps()).unwrap_or(false) as jboolean
}
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_nightrust_player_Native_overStay(_: JNIEnv, _: JClass) -> jfloat {
    with(|p| p.over_stay()).unwrap_or(0.0)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_nightrust_player_Native_text(env: JNIEnv, _: JClass, i: jint) -> jstring {
    let s = with(|p| p.p.texts.get(i as usize).cloned()).flatten().unwrap_or_default();
    env.new_string(s).map_or(std::ptr::null_mut(), |s| s.into_raw())
}

/// [width, pixels...], or empty when the picture is gone.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_nightrust_player_Native_picture(mut env: JNIEnv, _: JClass, id: jint) -> jintArray {
    let v = with(|p| p.pixels(id)).flatten().map(|(w, mut px)| {
        px.insert(0, w as i32);
        px
    });
    ints(&mut env, &v.unwrap_or_default())
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_nightrust_player_Native_tap(env: JNIEnv, _: JClass, x: jfloat, y: jfloat) -> jfloatArray {
    floats(&env, with(|p| p.tap(x, y).code()).unwrap_or_default())
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_nightrust_player_Native_back(env: JNIEnv, _: JClass) -> jfloatArray {
    floats(&env, with(|p| p.back().code()).unwrap_or_default())
}

/// The app was opened: the logo makes its entrance.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_nightrust_player_Native_introduce(_: JNIEnv, _: JClass) {
    with(|p| p.introduce());
}

/// Room taken by Android's own bars.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_nightrust_player_Native_edges(_: JNIEnv, _: JClass, top: jfloat, bottom: jfloat) {
    with(|p| p.shell.edges = (top, bottom));
}

/// Heights of the header and the settings bar, between which the page shows.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_nightrust_player_Native_hole(env: JNIEnv, _: JClass) -> jfloatArray {
    floats(&env, with(|p| p.hole()).unwrap_or_default())
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_nightrust_player_Native_through(_: JNIEnv, _: JClass, x: jfloat, y: jfloat) -> jboolean {
    with(|p| p.through(x, y)).unwrap_or(false) as jboolean
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_nightrust_player_Native_close(_: JNIEnv, _: JClass) {
    with(|p| p.shell.close());
}

fn java(env: &JNIEnv, s: String) -> jstring {
    env.new_string(s).map_or(std::ptr::null_mut(), |s| s.into_raw())
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_nightrust_player_Native_page(mut env: JNIEnv, _: JClass, key: JString) -> jstring {
    let key = string(&mut env, &key);
    java(&env, player_page(&key))
}
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_nightrust_player_Native_spotify(mut env: JNIEnv, _: JClass, key: JString) -> jstring {
    let key = string(&mut env, &key);
    java(&env, spotify_script(&key))
}
/// The hidden page says something, as JSON.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_nightrust_player_Native_heard(mut env: JNIEnv, _: JClass, json: JString) {
    let json = string(&mut env, &json);
    with(|p| p.music.receive(&json));
}
/// Looks for a newer NightRust once a day. The path of a downloaded one to install, or a line to show, or nothing.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_nightrust_player_Native_update(env: JNIEnv, _: JClass) -> jstring {
    java(&env, with(|p| p.step_update()).unwrap_or_default())
}
/// Android did not install the update, for this reason, or because the user said no.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_nightrust_player_Native_refused(mut env: JNIEnv, _: JClass, why: JString) {
    let why = string(&mut env, &why);
    with(|p| p.update_refused(why));
}
/// JavaScript for the hidden page, or "reload" when it has to start afresh.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_nightrust_player_Native_script(env: JNIEnv, _: JClass) -> jstring {
    java(&env, with(script).unwrap_or_default())
}
/// The hidden page is gone or about to be loaded again.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_nightrust_player_Native_stopped(_: JNIEnv, _: JClass) {
    with(|p| p.music.stopped());
}
/// The service whose hidden page is needed: 0 YouTube Music, 1 Spotify, -1 none yet.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_nightrust_player_Native_wanted(_: JNIEnv, _: JClass) -> jint {
    with(|p| wanted(p)).unwrap_or(-1)
}
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_nightrust_player_Native_hasSong(_: JNIEnv, _: JClass) -> jboolean {
    with(|p| p.music.song().is_some()).unwrap_or(false) as jboolean
}
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_nightrust_player_Native_playing(_: JNIEnv, _: JClass) -> jboolean {
    with(|p| p.music.playing).unwrap_or(false) as jboolean
}
/// Whether Spotify's own app was chosen over the player here.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_nightrust_player_Native_outside(_: JNIEnv, _: JClass) -> jboolean {
    with(|p| p.outside()).unwrap_or(false) as jboolean
}
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_nightrust_player_Native_pause(_: JNIEnv, _: JClass) {
    with(|p| p.music.set_playing(false));
}
/// 1 previous, 3 next, 4 play, 5 pause, for the notification, the lock screen and headsets.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_nightrust_player_Native_command(_: JNIEnv, _: JClass, what: jint) {
    with(|p| command(p, what));
}
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_nightrust_player_Native_seek(_: JNIEnv, _: JClass, to: jfloat) {
    with(|p| p.music.seek(to));
}
/// The built-in player's song: title, artist, length and position, one per line.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_nightrust_player_Native_now(env: JNIEnv, _: JClass) -> jstring {
    java(&env, with(|p| now(p)).flatten().unwrap_or_default())
}
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_nightrust_player_Native_clock(mut env: JNIEnv, _: JClass, time: JString, date: JString) {
    let (time, date) = (string(&mut env, &time), string(&mut env, &date));
    with(|p| p.set_clock(time, date));
}
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_nightrust_player_Native_full(_: JNIEnv, _: JClass, on: jboolean) {
    with(|p| p.set_night(on != 0));
}
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_nightrust_player_Native_search(mut env: JNIEnv, _: JClass, text: JString) {
    let text = string(&mut env, &text);
    with(|p| p.search_for(&text));
}
/// Where the search field is: left, top, width, height.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_nightrust_player_Native_field(env: JNIEnv, _: JClass) -> jfloatArray {
    let r = with(|p| p.field()).unwrap_or(painter::rect(0.0, 0.0, 0.0, 0.0));
    floats(&env, [r.x, r.y, r.w, r.h])
}
/// Colours of the field while typing: text, hint and ground.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_nightrust_player_Native_look(mut env: JNIEnv, _: JClass) -> jintArray {
    let v = with(|p| p.field_look()).unwrap_or([-1, -1, 0]);
    ints(&mut env, &v.to_vec())
}
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_nightrust_player_Native_signing(_: JNIEnv, _: JClass) -> jboolean {
    with(|p| p.signing).unwrap_or(false) as jboolean
}
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_nightrust_player_Native_setSigning(_: JNIEnv, _: JClass, on: jboolean) {
    with(|p| p.signing = on != 0);
}
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_nightrust_player_Native_press(_: JNIEnv, _: JClass, x: jfloat, y: jfloat) -> jboolean {
    with(|p| p.press(x, y)).unwrap_or(false) as jboolean
}
/// A finger rests on something. Says whether that opened a menu.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_nightrust_player_Native_hold(_: JNIEnv, _: JClass, x: jfloat, y: jfloat) -> jboolean {
    with(|p| p.hold(x, y)).unwrap_or(false) as jboolean
}
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_nightrust_player_Native_drag(_: JNIEnv, _: JClass, x: jfloat, y: jfloat) -> jboolean {
    with(|p| p.drag(x, y)).unwrap_or(false) as jboolean
}
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_nightrust_player_Native_release(env: JNIEnv, _: JClass, vx: jfloat, vy: jfloat) -> jfloatArray {
    floats(&env, with(|p| p.release(vx, vy).code()).unwrap_or_default())
}

fn floats<const N: usize>(env: &JNIEnv, v: [f32; N]) -> jfloatArray {
    let Ok(a) = env.new_float_array(N as i32) else { return std::ptr::null_mut() };
    let _ = env.set_float_array_region(&a, 0, &v);
    a.into_raw()
}
