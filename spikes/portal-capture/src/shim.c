/* Thin layer over libpipewire. No published `pipewire` crate builds against
 * 0.3.48, and the SPA helpers are inline C, so C is the smallest binding. */
#include <errno.h>
#include <linux/dma-buf.h>
#include <pipewire/pipewire.h>
#include <spa/param/video/format-utils.h>
#include <spa/debug/types.h>
#include <spa/utils/result.h>
#include <spa/param/video/type-info.h>
#include <stdio.h>
#include <sys/ioctl.h>
#include <sys/mman.h>
#include <time.h>

struct cap_frame {
    int64_t time_ns, pts_ns;
    const uint8_t *pixels; /* NULL when only the cursor changed */
    uint32_t width, height, stride, format, buffer_type;
    int32_t has_cursor, x, y;
    const uint8_t *bitmap; /* NULL when the cursor image did not change */
    int32_t hot_x, hot_y;
    uint32_t bmp_w, bmp_h, bmp_stride, bmp_format;
};
typedef void (*cap_cb)(void *, const struct cap_frame *);

struct cap {
    struct pw_main_loop *loop;
    struct pw_stream *stream;
    struct spa_video_info_raw fmt;
    int dmabuf, error;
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
    fprintf(stderr, "stream: %s%s%s\n", pw_stream_state_as_string(st), err ? ": " : "", err ? err : "");
    if (st == PW_STREAM_STATE_ERROR || (st == PW_STREAM_STATE_UNCONNECTED && old > st)) {
        c->error = 1;
        pw_main_loop_quit(c->loop);
    }
}

static void on_param(void *d, uint32_t id, const struct spa_pod *p) {
    struct cap *c = d;
    if (!p || id != SPA_PARAM_Format || spa_format_video_raw_parse(p, &c->fmt) < 0) return;
    fprintf(stderr, "format: %s %ux%u, max %u/%u fps\n",
            spa_debug_type_find_name(spa_type_video_format, c->fmt.format), c->fmt.size.width,
            c->fmt.size.height, c->fmt.max_framerate.num, c->fmt.max_framerate.denom);
    uint8_t buf[1024];
    struct spa_pod_builder b = SPA_POD_BUILDER_INIT(buf, sizeof buf);
    int types = (1 << SPA_DATA_MemFd) | (1 << SPA_DATA_MemPtr);
    if (c->dmabuf) types = 1 << SPA_DATA_DmaBuf;
#define CURSOR_SIZE(w, h) (int)(sizeof(struct spa_meta_cursor) + sizeof(struct spa_meta_bitmap) + (w) * (h) * 4)
    const struct spa_pod *params[] = {
        spa_pod_builder_add_object(&b, SPA_TYPE_OBJECT_ParamBuffers, SPA_PARAM_Buffers,
            SPA_PARAM_BUFFERS_buffers, SPA_POD_CHOICE_RANGE_Int(8, 2, 16),
            SPA_PARAM_BUFFERS_dataType, SPA_POD_CHOICE_FLAGS_Int(types)),
        spa_pod_builder_add_object(&b, SPA_TYPE_OBJECT_ParamMeta, SPA_PARAM_Meta,
            SPA_PARAM_META_type, SPA_POD_Id(SPA_META_Header),
            SPA_PARAM_META_size, SPA_POD_Int(sizeof(struct spa_meta_header))),
        spa_pod_builder_add_object(&b, SPA_TYPE_OBJECT_ParamMeta, SPA_PARAM_Meta,
            SPA_PARAM_META_type, SPA_POD_Id(SPA_META_Cursor),
            SPA_PARAM_META_size, SPA_POD_CHOICE_RANGE_Int(
                CURSOR_SIZE(384, 384), CURSOR_SIZE(1, 1), CURSOR_SIZE(384, 384))),
    };
    pw_stream_update_params(c->stream, params, 3);
}

/* Map buffers here, so shared memory and DMA-BUF take the same path. */
static void on_add(void *d, struct pw_buffer *pb) {
    struct spa_data *s = &pb->buffer->datas[0];
    pb->user_data = NULL;
    if (s->type != SPA_DATA_MemFd && s->type != SPA_DATA_DmaBuf) return;
    size_t len = s->maxsize + s->mapoffset;
    struct cap *c = d;
    if (s->type == SPA_DATA_DmaBuf) {
        off_t end = lseek(s->fd, 0, SEEK_END);
        len = end > 0 ? (size_t)end : (size_t)c->fmt.size.width * c->fmt.size.height * 4;
    }
    void *p = mmap(NULL, len, PROT_READ, MAP_SHARED, s->fd, 0);
    if (p == MAP_FAILED) { perror("mmap"); return; }
    struct mapping *m = malloc(sizeof *m);
    *m = (struct mapping){ p, len };
    pb->user_data = m;
}
static void on_remove(void *d, struct pw_buffer *pb) {
    (void)d;
    struct mapping *m = pb->user_data;
    if (m) { munmap(m->ptr, m->len); free(m); pb->user_data = NULL; }
}

static void sync_dmabuf(int fd, uint64_t flags) {
    struct dma_buf_sync s = { .flags = flags | DMA_BUF_SYNC_READ };
    while (ioctl(fd, DMA_BUF_IOCTL_SYNC, &s) == -1 && errno == EINTR) {}
}

static void on_process(void *d) {
    struct cap *c = d;
    struct pw_buffer *pb;
    /* Handle every queued buffer: each may carry a cursor position. */
    while ((pb = pw_stream_dequeue_buffer(c->stream))) {
        struct spa_buffer *sb = pb->buffer;
        struct spa_data *s = &sb->datas[0];
        struct cap_frame f = { .time_ns = mono(), .width = c->fmt.size.width, .height = c->fmt.size.height,
                               .format = c->fmt.format, .buffer_type = s->type, .stride = s->chunk->stride };
        struct spa_meta_header *h = spa_buffer_find_meta_data(sb, SPA_META_Header, sizeof *h);
        if (h) f.pts_ns = h->pts;
        struct mapping *m = pb->user_data;
        int ok = s->chunk->size > 0 && !(s->chunk->flags & SPA_CHUNK_FLAG_CORRUPTED);
        if (h && (h->flags & SPA_META_HEADER_FLAG_CORRUPTED)) ok = 0;
        if (ok && m && s->mapoffset + s->chunk->offset + (size_t)f.stride * f.height <= m->len)
            f.pixels = (uint8_t *)m->ptr + s->mapoffset + s->chunk->offset;
        else if (ok && !m && s->data)
            f.pixels = (uint8_t *)s->data + s->chunk->offset;

        struct spa_meta *meta = spa_buffer_find_meta(sb, SPA_META_Cursor);
        struct spa_meta_cursor *k = meta ? meta->data : NULL;
        if (k && meta->size >= sizeof *k && spa_meta_cursor_is_valid(k)) {
            f.has_cursor = 1;
            f.x = k->position.x; f.y = k->position.y;
            f.hot_x = k->hotspot.x; f.hot_y = k->hotspot.y;
            if (k->bitmap_offset >= sizeof *k && k->bitmap_offset + sizeof(struct spa_meta_bitmap) <= meta->size) {
                struct spa_meta_bitmap *bm = SPA_PTROFF(k, k->bitmap_offset, struct spa_meta_bitmap);
                uint64_t need = (uint64_t)k->bitmap_offset + bm->offset + (uint64_t)bm->stride * bm->size.height;
                if (bm->format && bm->offset >= sizeof *bm && bm->stride > 0 && need <= meta->size) {
                    f.bitmap = SPA_PTROFF(bm, bm->offset, uint8_t);
                    f.bmp_w = bm->size.width; f.bmp_h = bm->size.height;
                    f.bmp_stride = bm->stride; f.bmp_format = bm->format;
                }
            }
        }
        int sync = f.pixels && s->type == SPA_DATA_DmaBuf;
        if (sync) sync_dmabuf(s->fd, DMA_BUF_SYNC_START);
        c->cb(c->user, &f);
        if (sync) sync_dmabuf(s->fd, DMA_BUF_SYNC_END);
        pw_stream_queue_buffer(c->stream, pb);
    }
}

static void on_timeout(void *d, uint64_t n) {
    (void)n;
    pw_main_loop_quit(((struct cap *)d)->loop);
}

static const struct pw_stream_events events = {
    PW_VERSION_STREAM_EVENTS,
    .state_changed = on_state, .param_changed = on_param,
    .add_buffer = on_add, .remove_buffer = on_remove, .process = on_process,
};

/* Takes ownership of fd. Returns 0 on success. */
int cap_run(int fd, uint32_t node, int dmabuf, int seconds, cap_cb cb, void *user) {
    pw_init(NULL, NULL);
    struct cap c = { .dmabuf = dmabuf, .cb = cb, .user = user };
    c.loop = pw_main_loop_new(NULL);
    struct pw_context *ctx = pw_context_new(pw_main_loop_get_loop(c.loop), NULL, 0);
    struct pw_core *core = pw_context_connect_fd(ctx, fd, NULL, 0);
    if (!core) { perror("connect to PipeWire"); return 1; }
    c.stream = pw_stream_new(core, "swoomo-spike", pw_properties_new(
        PW_KEY_MEDIA_TYPE, "Video", PW_KEY_MEDIA_CATEGORY, "Capture", PW_KEY_MEDIA_ROLE, "Screen", NULL));
    struct spa_hook hook;
    spa_zero(hook);
    pw_stream_add_listener(c.stream, &hook, &events, &c);

    uint8_t buf[1024];
    struct spa_pod_builder b = SPA_POD_BUILDER_INIT(buf, sizeof buf);
    struct spa_pod_frame fr;
    spa_pod_builder_push_object(&b, &fr, SPA_TYPE_OBJECT_Format, SPA_PARAM_EnumFormat);
    spa_pod_builder_add(&b,
        SPA_FORMAT_mediaType, SPA_POD_Id(SPA_MEDIA_TYPE_video),
        SPA_FORMAT_mediaSubtype, SPA_POD_Id(SPA_MEDIA_SUBTYPE_raw),
        SPA_FORMAT_VIDEO_format, SPA_POD_Id(SPA_VIDEO_FORMAT_BGRx), 0);
    if (dmabuf) {
        /* GNOME 42 uses DMA-BUF only if we offer this "implicit" modifier. */
        spa_pod_builder_prop(&b, SPA_FORMAT_VIDEO_modifier, SPA_POD_PROP_FLAG_MANDATORY);
        spa_pod_builder_long(&b, 0x00ffffffffffffffLL);
    }
    spa_pod_builder_add(&b,
        SPA_FORMAT_VIDEO_size, SPA_POD_CHOICE_RANGE_Rectangle(
            &SPA_RECTANGLE(1920, 1080), &SPA_RECTANGLE(1, 1), &SPA_RECTANGLE(16384, 16384)),
        SPA_FORMAT_VIDEO_framerate, SPA_POD_Fraction(&SPA_FRACTION(0, 1)),
        SPA_FORMAT_VIDEO_maxFramerate, SPA_POD_CHOICE_RANGE_Fraction(
            &SPA_FRACTION(240, 1), &SPA_FRACTION(1, 1), &SPA_FRACTION(240, 1)), 0);
    const struct spa_pod *params[] = { spa_pod_builder_pop(&b, &fr) };
    int r = pw_stream_connect(c.stream, PW_DIRECTION_INPUT, node, PW_STREAM_FLAG_AUTOCONNECT, params, 1);
    if (r < 0) { fprintf(stderr, "stream connect: %s\n", spa_strerror(r)); c.error = 1; }
    else {
        struct pw_loop *l = pw_main_loop_get_loop(c.loop);
        struct timespec t = { .tv_sec = seconds };
        pw_loop_update_timer(l, pw_loop_add_timer(l, on_timeout, &c), &t, NULL, false);
        pw_main_loop_run(c.loop);
    }
    int err = c.error;
    spa_hook_remove(&hook);
    pw_stream_destroy(c.stream);
    pw_core_disconnect(core);
    pw_context_destroy(ctx);
    pw_main_loop_destroy(c.loop);
    return err;
}
