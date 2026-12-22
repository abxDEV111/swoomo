/* Thin layer over libpipewire, which is loaded at runtime: without it, only
 * Wayland recording is missing. No published `pipewire` crate builds against
 * 0.3.48, and the SPA helpers are inline C, so C is the smallest binding. */
#include <dlfcn.h>
#include <errno.h>
#include <pipewire/pipewire.h>
#include <spa/param/video/format-utils.h>
#include <spa/utils/result.h>
#include <stdio.h>
#include <sys/mman.h>
#include <time.h>

/* Every library function used here. The inline helpers call none. */
#define FUNCTIONS(F) \
    F(pw_init) F(pw_main_loop_new) F(pw_main_loop_get_loop) F(pw_main_loop_run) \
    F(pw_main_loop_quit) F(pw_main_loop_destroy) F(pw_context_new) F(pw_context_connect_fd) \
    F(pw_context_destroy) F(pw_core_disconnect) F(pw_properties_new) F(pw_stream_new) \
    F(pw_stream_add_listener) F(pw_stream_connect) F(pw_stream_update_params) \
    F(pw_stream_dequeue_buffer) F(pw_stream_queue_buffer) F(pw_stream_destroy)
#define DECLARE(f) static __typeof__(f) *p_##f;
FUNCTIONS(DECLARE)

/* Returns 0 when PipeWire can be used. */
int swoomo_pw_load(void) {
    static int state = 1;
    if (state != 1) return state;
    void *lib = dlopen("libpipewire-0.3.so.0", RTLD_NOW | RTLD_GLOBAL);
    if (!lib) return state = -1;
#define FIND(f) if (!(p_##f = (__typeof__(f) *)dlsym(lib, #f))) return state = -2;
    FUNCTIONS(FIND)
    p_pw_init(NULL, NULL);
    return state = 0;
}

struct cap_frame {
    int64_t time_ns, pts_ns;
    const uint8_t *pixels; /* NULL when only the cursor changed */
    uint32_t width, height, stride;
    int32_t swap_red_blue;
    int32_t cursor; /* 1: at x,y. -1: hidden. 0: nothing new */
    int32_t x, y, hot_x, hot_y;
    const uint8_t *bitmap; /* NULL when the cursor image did not change */
    uint32_t bmp_w, bmp_h, bmp_stride;
    int32_t bmp_rgba;
};
/* Called for every buffer, and with NULL about every 20 ms. Returns nonzero to stop. */
typedef int (*cap_cb)(void *, const struct cap_frame *);

struct cap {
    struct pw_main_loop *loop;
    struct pw_stream *stream;
    struct spa_video_info_raw fmt;
    int streaming, ended;
    char *error;
    size_t error_len;
    cap_cb cb;
    void *user;
};
struct mapping { void *ptr; size_t len; };

static int64_t mono(void) {
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return t.tv_sec * 1000000000LL + t.tv_nsec;
}

static void on_state(void *d, enum pw_stream_state old, enum pw_stream_state st, const char *err) {
    struct cap *c = d;
    if (st == PW_STREAM_STATE_STREAMING) c->streaming = 1;
    if (st == PW_STREAM_STATE_ERROR) snprintf(c->error, c->error_len, "%s", err ? err : "unknown error");
    if (st == PW_STREAM_STATE_ERROR || (st == PW_STREAM_STATE_UNCONNECTED && old > st)) {
        c->ended = 1;
        p_pw_main_loop_quit(c->loop);
    }
}

static void on_param(void *d, uint32_t id, const struct spa_pod *p) {
    struct cap *c = d;
    if (!p || id != SPA_PARAM_Format || spa_format_video_raw_parse(p, &c->fmt) < 0) return;
    uint8_t buf[1024];
    struct spa_pod_builder b = SPA_POD_BUILDER_INIT(buf, sizeof buf);
    /* Shared memory only: reading a DMA-BUF with the CPU stalls for a second. */
    int types = (1 << SPA_DATA_MemFd) | (1 << SPA_DATA_MemPtr);
#define CURSOR_SIZE(w, h) (int)(sizeof(struct spa_meta_cursor) + sizeof(struct spa_meta_bitmap) + (w) * (h) * 4)
    const struct spa_pod *params[] = {
        spa_pod_builder_add_object(&b, SPA_TYPE_OBJECT_ParamBuffers, SPA_PARAM_Buffers,
            SPA_PARAM_BUFFERS_buffers, SPA_POD_CHOICE_RANGE_Int(8, 2, 16),
            SPA_PARAM_BUFFERS_dataType, SPA_POD_CHOICE_FLAGS_Int(types)),
        spa_pod_builder_add_object(&b, SPA_TYPE_OBJECT_ParamMeta, SPA_PARAM_Meta,
            SPA_PARAM_META_type, SPA_POD_Id(SPA_META_Header),
            SPA_PARAM_META_size, SPA_POD_Int(sizeof(struct spa_meta_header))),
        spa_pod_builder_add_object(&b, SPA_TYPE_OBJECT_ParamMeta, SPA_PARAM_Meta,
            SPA_PARAM_META_type, SPA_POD_Id(SPA_META_VideoCrop),
            SPA_PARAM_META_size, SPA_POD_Int(sizeof(struct spa_meta_region))),
        spa_pod_builder_add_object(&b, SPA_TYPE_OBJECT_ParamMeta, SPA_PARAM_Meta,
            SPA_PARAM_META_type, SPA_POD_Id(SPA_META_Cursor),
            SPA_PARAM_META_size, SPA_POD_CHOICE_RANGE_Int(
                CURSOR_SIZE(384, 384), CURSOR_SIZE(1, 1), CURSOR_SIZE(384, 384))),
    };
    p_pw_stream_update_params(c->stream, params, 4);
}

static void on_add(void *d, struct pw_buffer *pb) {
    (void)d;
    struct spa_data *s = &pb->buffer->datas[0];
    pb->user_data = NULL;
    if (s->type != SPA_DATA_MemFd) return;
    size_t len = (size_t)s->maxsize + s->mapoffset;
    void *p = mmap(NULL, len, PROT_READ, MAP_SHARED, s->fd, 0);
    if (p == MAP_FAILED) return;
    struct mapping *m = malloc(sizeof *m);
    if (!m) { munmap(p, len); return; }
    *m = (struct mapping){ p, len };
    pb->user_data = m;
}
static void on_remove(void *d, struct pw_buffer *pb) {
    (void)d;
    struct mapping *m = pb->user_data;
    if (m) { munmap(m->ptr, m->len); free(m); pb->user_data = NULL; }
}

/* All sizes and offsets come from the compositor and are checked against the
 * mapped memory before use. */
static void read_pixels(struct cap *c, struct pw_buffer *pb, struct cap_frame *f) {
    struct spa_buffer *sb = pb->buffer;
    struct spa_data *s = &sb->datas[0];
    struct spa_meta_header *h = spa_buffer_find_meta_data(sb, SPA_META_Header, sizeof *h);
    if (h) f->pts_ns = h->pts;
    if (s->chunk->size == 0 || (s->chunk->flags & SPA_CHUNK_FLAG_CORRUPTED)) return;
    if (h && (h->flags & SPA_META_HEADER_FLAG_CORRUPTED)) return;
    const uint8_t *base;
    size_t room;
    struct mapping *m = pb->user_data;
    if (m) {
        if (s->mapoffset + (size_t)s->chunk->offset > m->len) return;
        base = (uint8_t *)m->ptr + s->mapoffset + s->chunk->offset;
        room = m->len - s->mapoffset - s->chunk->offset;
    } else if (s->data && s->chunk->offset <= s->maxsize) {
        base = (uint8_t *)s->data + s->chunk->offset;
        room = s->maxsize - s->chunk->offset;
    } else return;

    /* A window arrives in a larger buffer, with its place inside it. */
    uint32_t x = 0, y = 0, w = c->fmt.size.width, hgt = c->fmt.size.height;
    struct spa_meta_region *r = spa_buffer_find_meta_data(sb, SPA_META_VideoCrop, sizeof *r);
    if (r && spa_meta_region_is_valid(r)) {
        int64_t cx = r->region.position.x, cy = r->region.position.y;
        if (cx >= 0 && cy >= 0 && cx + (int64_t)r->region.size.width <= w && cy + (int64_t)r->region.size.height <= hgt) {
            x = cx; y = cy; w = r->region.size.width; hgt = r->region.size.height;
        }
    }
    int32_t stride = s->chunk->stride;
    if (stride <= 0 || w == 0 || hgt == 0 || (size_t)stride < ((size_t)x + w) * 4) return;
    if ((size_t)stride * (y + (size_t)hgt - 1) + ((size_t)x + w) * 4 > room) return;
    f->pixels = base + (size_t)stride * y + (size_t)x * 4;
    f->width = w;
    f->height = hgt;
    f->stride = stride;
    f->swap_red_blue = c->fmt.format == SPA_VIDEO_FORMAT_RGBx || c->fmt.format == SPA_VIDEO_FORMAT_RGBA;
}

static void read_cursor(struct spa_buffer *sb, struct cap_frame *f) {
    struct spa_meta *meta = spa_buffer_find_meta(sb, SPA_META_Cursor);
    if (!meta || meta->size < sizeof(struct spa_meta_cursor)) return;
    struct spa_meta_cursor *k = meta->data;
    if (!spa_meta_cursor_is_valid(k)) { f->cursor = -1; return; }
    f->cursor = 1;
    f->x = k->position.x; f->y = k->position.y;
    f->hot_x = k->hotspot.x; f->hot_y = k->hotspot.y;
    if (k->bitmap_offset < sizeof *k || k->bitmap_offset + sizeof(struct spa_meta_bitmap) > meta->size) return;
    struct spa_meta_bitmap *bm = SPA_PTROFF(k, k->bitmap_offset, struct spa_meta_bitmap);
    uint64_t need = (uint64_t)k->bitmap_offset + bm->offset + (uint64_t)(uint32_t)bm->stride * bm->size.height;
    if (!bm->format || bm->offset < sizeof *bm || bm->stride <= 0 || need > meta->size) return;
    if ((uint64_t)bm->stride < (uint64_t)bm->size.width * 4) return;
    if (bm->format != SPA_VIDEO_FORMAT_RGBA && bm->format != SPA_VIDEO_FORMAT_BGRA) return;
    f->bitmap = SPA_PTROFF(bm, bm->offset, uint8_t);
    f->bmp_w = bm->size.width; f->bmp_h = bm->size.height;
    f->bmp_stride = bm->stride; f->bmp_rgba = bm->format == SPA_VIDEO_FORMAT_RGBA;
}

static void on_process(void *d) {
    struct cap *c = d;
    struct pw_buffer *pb;
    /* Handle every queued buffer: each may carry a cursor position. */
    while ((pb = p_pw_stream_dequeue_buffer(c->stream))) {
        struct cap_frame f = { .time_ns = mono() };
        read_pixels(c, pb, &f);
        read_cursor(pb->buffer, &f);
        int stop = c->cb(c->user, &f);
        p_pw_stream_queue_buffer(c->stream, pb);
        if (stop) { p_pw_main_loop_quit(c->loop); return; }
    }
}

static void on_tick(void *d, uint64_t n) {
    (void)n;
    struct cap *c = d;
    if (c->cb(c->user, NULL)) p_pw_main_loop_quit(c->loop);
}

static const struct pw_stream_events events = {
    PW_VERSION_STREAM_EVENTS,
    .state_changed = on_state, .param_changed = on_param,
    .add_buffer = on_add, .remove_buffer = on_remove, .process = on_process,
};

/* Takes ownership of fd. Returns 0 when stopped, 1 when the source ended, and
 * -1 with a message in `error`. */
int swoomo_cap_run(int fd, uint32_t node, cap_cb cb, void *user, char *error, size_t error_len) {
    struct cap c = { .cb = cb, .user = user, .error = error, .error_len = error_len };
    int result = -1;
    c.loop = p_pw_main_loop_new(NULL);
    if (!c.loop) { snprintf(error, error_len, "cannot start PipeWire"); return -1; }
    struct pw_context *ctx = p_pw_context_new(p_pw_main_loop_get_loop(c.loop), NULL, 0);
    struct pw_core *core = ctx ? p_pw_context_connect_fd(ctx, fd, NULL, 0) : NULL;
    if (!core) { snprintf(error, error_len, "cannot connect to PipeWire"); goto no_core; }
    c.stream = p_pw_stream_new(core, "Swoomo", p_pw_properties_new(
        PW_KEY_MEDIA_TYPE, "Video", PW_KEY_MEDIA_CATEGORY, "Capture", PW_KEY_MEDIA_ROLE, "Screen", NULL));
    if (!c.stream) { snprintf(error, error_len, "cannot open a PipeWire stream"); goto no_stream; }
    struct spa_hook hook;
    spa_zero(hook);
    p_pw_stream_add_listener(c.stream, &hook, &events, &c);

    uint8_t buf[1024];
    struct spa_pod_builder b = SPA_POD_BUILDER_INIT(buf, sizeof buf);
    const struct spa_pod *params[] = { spa_pod_builder_add_object(&b,
        SPA_TYPE_OBJECT_Format, SPA_PARAM_EnumFormat,
        SPA_FORMAT_mediaType, SPA_POD_Id(SPA_MEDIA_TYPE_video),
        SPA_FORMAT_mediaSubtype, SPA_POD_Id(SPA_MEDIA_SUBTYPE_raw),
        SPA_FORMAT_VIDEO_format, SPA_POD_CHOICE_ENUM_Id(5, SPA_VIDEO_FORMAT_BGRx,
            SPA_VIDEO_FORMAT_BGRx, SPA_VIDEO_FORMAT_BGRA, SPA_VIDEO_FORMAT_RGBx, SPA_VIDEO_FORMAT_RGBA),
        SPA_FORMAT_VIDEO_size, SPA_POD_CHOICE_RANGE_Rectangle(
            &SPA_RECTANGLE(1920, 1080), &SPA_RECTANGLE(1, 1), &SPA_RECTANGLE(16384, 16384)),
        SPA_FORMAT_VIDEO_framerate, SPA_POD_Fraction(&SPA_FRACTION(0, 1)),
        SPA_FORMAT_VIDEO_maxFramerate, SPA_POD_CHOICE_RANGE_Fraction(
            &SPA_FRACTION(240, 1), &SPA_FRACTION(1, 1), &SPA_FRACTION(240, 1))) };
    int r = p_pw_stream_connect(c.stream, PW_DIRECTION_INPUT, node, PW_STREAM_FLAG_AUTOCONNECT, params, 1);
    if (r < 0) snprintf(error, error_len, "cannot open the screen: %s", spa_strerror(r));
    else {
        struct pw_loop *l = p_pw_main_loop_get_loop(c.loop);
        struct timespec t = { .tv_nsec = 20000000 };
        struct spa_source *timer = pw_loop_add_timer(l, on_tick, &c);
        pw_loop_update_timer(l, timer, &t, &t, false);
        p_pw_main_loop_run(c.loop);
        pw_loop_destroy_source(l, timer);
        /* An error after pictures arrived means that sharing was ended. */
        result = !c.ended ? 0 : c.streaming ? 1 : -1;
    }
    spa_hook_remove(&hook);
    p_pw_stream_destroy(c.stream);
no_stream:
    p_pw_core_disconnect(core);
no_core:
    if (ctx) p_pw_context_destroy(ctx);
    p_pw_main_loop_destroy(c.loop);
    return result;
}
