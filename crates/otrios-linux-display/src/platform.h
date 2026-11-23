/* SPDX-License-Identifier: Apache-2.0 */
#ifndef OTRIOS_PLATFORM_H
#define OTRIOS_PLATFORM_H
#include <stdint.h>
#include <stddef.h>
typedef struct ot_display ot_display;
typedef struct ot_touch_source ot_touch_source;
#define OT_MAX_SCENE_SLOTS 132u
typedef struct { uint64_t usec; uint32_t sequence, crtc; } ot_flip;
typedef struct { int32_t phase; uint32_t id; float x, y; uint64_t age_us; } ot_touch;
typedef struct { uint32_t width,height,format,stride; int32_t red,green,blue,alpha; } ot_info;
ot_display *ot_open(const char *card,const char *input,uint32_t width,uint32_t height,int rgb565,int headless,char *error,size_t capacity);
void ot_close(ot_display *d);
const char *ot_error(ot_display *d);
void ot_get_info(ot_display *d,ot_info *info);
/* Internal ABI: Rust validates finite scalar/colour/attribute contents before
 * these synchronous calls. C validates dimensions, ranges and owned allocations. */
/* Retained world buffers: bounded synchronous inputs, no borrowed pointers retained. */
int ot_world_upload(ot_display *d,uint32_t slot,const float *vertices,size_t floats);
int ot_world_frame(ot_display *d,const uint32_t *slots,const float *origins,const float *styles,size_t count,const float *camera);
int ot_upload(ot_display *d,uint32_t slot,const float *vertices,size_t floats);
/* Static model overlay: 12 floats per vertex, four words per draw
 * (first,count,texture slot,double sided). Texture pixels are copied to GL. */
int ot_model_texture(ot_display *d,uint32_t slot,uint32_t width,uint32_t height,int repeat_s,int repeat_t,const uint8_t *rgba,size_t bytes);
int ot_model_upload(ot_display *d,const float *vertices,size_t floats,const uint32_t *draws,size_t words,const float *depth);
int ot_set_font(ot_display *d,uint32_t cw,uint32_t ch,const float *curves,size_t curve_floats,uint32_t bw,uint32_t bh,const uint8_t *bands,size_t band_bytes);
typedef int (*ot_emoji_rasterizer)(void *context,uint32_t id,uint8_t *alpha,size_t bytes);
void ot_set_emoji_rasterizer(ot_display *d,ot_emoji_rasterizer rasterize,void *context);
int ot_upload_text(ot_display *d,uint32_t slot,const float *vertices,size_t floats,const uint32_t *draws,size_t draw_words);
int ot_linear_scene(ot_display *d);
void ot_text_stats(ot_display *d,uint64_t *stats);
int ot_draw(ot_display *d,const float *projection,int animated);
int ot_draw_slots(ot_display *d,const float *projection,const uint32_t *slots,size_t count);
int ot_retire_slot(ot_display *d,uint32_t slot);
int ot_present(ot_display *d,ot_flip *flip);
int ot_text_paints(ot_display *d,uint32_t slot,const float *paints,size_t floats);
int ot_text_styles(ot_display *d,uint32_t slot,const float *styles,size_t floats);
int ot_text_views(ot_display *d,uint32_t slot,const float *views,size_t floats);
int ot_input(ot_display *d,ot_touch *events,size_t capacity);
/* Independent evdev owner. Create/read/destroy on its input thread; no GL calls. */
ot_touch_source *ot_touch_open(const char *path,char *error,size_t capacity);
const char *ot_touch_error(ot_touch_source *input);
int ot_touch_read(ot_touch_source *input,ot_touch *events,size_t capacity);
void ot_touch_close(ot_touch_source *input);
int ot_pixels(ot_display *d,uint8_t *rgba,size_t length);
#endif
