// The Rust side, src/ios.rs. Call only from the main thread.
#pragma once
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

typedef struct { float a, b, c, d; } Four;
typedef size_t (*Measure)(const uint8_t *_Nonnull text, size_t bytes, int32_t face, float *_Nonnull out, size_t room);

void nr_start(const char *_Nonnull folder, Measure _Nonnull measure);
void nr_access(int32_t access);
void nr_column(float width);
float nr_beside(void);
const int32_t *_Nonnull nr_frame(float w, float h, size_t *_Nonnull count);
const char *_Nonnull nr_text(int32_t i);
const int32_t *_Nonnull nr_picture(int32_t id, int32_t *_Nonnull across, size_t *_Nonnull count);
Four nr_tap(float x, float y);
Four nr_back(void);
void nr_introduce(void);
void nr_edges(float top, float bottom);
Four nr_hole(void);
bool nr_through(float x, float y);
const char *_Nonnull nr_page(const char *_Nonnull key);
const char *_Nonnull nr_spotify(const char *_Nonnull key);
void nr_heard(const char *_Nonnull json);
const char *_Nonnull nr_script(void);
void nr_stopped(void);
int32_t nr_wanted(void);
bool nr_has_song(void);
bool nr_playing(void);
bool nr_meant(void);
void nr_command(int32_t what);
void nr_seek(float to);
const char *_Nonnull nr_now(void);
void nr_clock(const char *_Nonnull time, const char *_Nonnull date);
void nr_full(bool on);
void nr_search(const char *_Nonnull text);
Four nr_field(void);
int32_t nr_look(int32_t which);
bool nr_signing(void);
void nr_set_signing(bool on);
bool nr_press(float x, float y);
bool nr_hold(float x, float y);
bool nr_drag(float x, float y);
Four nr_release(float vx, float vy);
