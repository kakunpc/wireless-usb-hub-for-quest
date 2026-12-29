/*
 * Minimal USB/IP server (protocol 1.1.1) for Android, no root.
 *
 * The Java side opens the tracker through UsbManager and hands us the
 * usbdevfs file descriptor. We serve OP_REQ_DEVLIST / OP_REQ_IMPORT on TCP
 * 3240 and forward CMD_SUBMIT / CMD_UNLINK as async usbdevfs URBs. Unlike the
 * Java UsbRequest API this supports isochronous endpoints (UVC cameras).
 */
#ifdef __ANDROID__
#include <jni.h>
#include <android/log.h>
#endif
#include <stdatomic.h>
#include <sys/time.h>
#include <pthread.h>
#include <poll.h>
#include <errno.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>
#include <time.h>
#include <sys/ioctl.h>
#include <sys/socket.h>
#include <netinet/in.h>
#include <netinet/tcp.h>
#include <arpa/inet.h>
#include <linux/usbdevice_fs.h>

#define TAG "QuestUsbIp"

#define USBIP_VERSION   0x0111
#define OP_REQ_DEVLIST  0x8005
#define OP_REP_DEVLIST  0x0005
#define OP_REQ_IMPORT   0x8003
#define OP_REP_IMPORT   0x0003
#define CMD_SUBMIT      1
#define CMD_UNLINK      2
#define RET_SUBMIT      3
#define RET_UNLINK      4

#define MAX_IF          32
#define MAX_ISO_PKTS    1024
#define USBFS_ISO_MAX   128          /* kernel limit of packets per usbdevfs URB */
#define MAX_XFER        (4 << 20)
#define EP_UNKNOWN      0xff

#ifdef __ANDROID__
#define logmsg(...) __android_log_print(ANDROID_LOG_INFO, TAG, __VA_ARGS__)
#else
#define logmsg(...) fprintf(stderr, __VA_ARGS__)
#endif

/* ---------- big-endian helpers / socket IO ---------- */

static void put32(uint8_t *p, uint32_t v) { p[0] = v >> 24; p[1] = v >> 16; p[2] = v >> 8; p[3] = v; }
static void put16(uint8_t *p, uint16_t v) { p[0] = v >> 8; p[1] = v; }
static uint32_t get32(const uint8_t *p) { return (uint32_t)p[0] << 24 | p[1] << 16 | p[2] << 8 | p[3]; }
static uint16_t get16(const uint8_t *p) { return p[0] << 8 | p[1]; }

static int raw_read(int s, void *buf, size_t n)
{
    uint8_t *p = buf;
    while (n) {
        ssize_t r = recv(s, p, n, 0);
        if (r < 0 && errno == EINTR) continue;
        if (r <= 0) return -1;
        p += r; n -= r;
    }
    return 0;
}

static int raw_write(int s, const void *buf, size_t n)
{
    const uint8_t *p = buf;
    while (n) {
        ssize_t r = send(s, p, n, MSG_NOSIGNAL);
        if (r < 0 && errno == EINTR) continue;
        if (r <= 0) return -1;
        p += r; n -= r;
    }
    return 0;
}

#include "record.h"

// One accepted session at a time. The worker owns RX. TX is serialized by
// send_lock during an import. Reset only after joining the reaper.
static int tunnel_method;
static struct {
    q_codec *tx, *rx;
    uint8_t wire_in[Q_RECORD], wire_out[Q_RECORD], decoded[Q_BLOCK];
    size_t pos, available;
    int idle_ms;
    int64_t second;
    size_t records, bytes;
} channel;

static int64_t now_ms(void)
{
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return (int64_t)t.tv_sec * 1000 + t.tv_nsec / 1000000;
}

static int transfer(int s, uint8_t *p, size_t n, int sending, int64_t deadline)
{
    struct pollfd f = { .fd = s, .events = sending ? POLLOUT : POLLIN };
    while (n) {
        int64_t left = deadline - now_ms();
        if (left <= 0) return -1;
        int ready = poll(&f, 1, (int)left);
        if (ready < 0 && errno == EINTR) continue;
        if (ready <= 0) return -1;
        ssize_t k = sending ? send(s, p, n, MSG_NOSIGNAL | MSG_DONTWAIT)
                            : recv(s, p, n, MSG_DONTWAIT);
        if (k < 0 && (errno == EINTR || errno == EAGAIN)) continue;
        if (k <= 0) return -1;
        p += k;
        n -= k;
    }
    return 0;
}

static int read_full(int s, void *buf, size_t n)
{
    if (!tunnel_method) return raw_read(s, buf, n);
    uint8_t *dst = buf, *wire = channel.wire_in;
    int64_t deadline = now_ms() + 5000;
    if (n && !channel.available) {
        // Idle timeout is distinct from the deadline to finish a partial message.
        if (transfer(s, wire, 1, 0, now_ms() + channel.idle_ms)) return -1;
        deadline = now_ms() + 5000;
    }
    size_t prefix = channel.available ? 0 : 1;
    while (n) {
        if (!channel.available) {
            if (transfer(s, wire+prefix, Q_HEADER-prefix, 0, deadline)) return -1;
            prefix = 0;
            size_t body = q_body(channel.rx, wire);
            if (!body || transfer(s, wire+Q_HEADER, body, 0, deadline)) return -1;
            channel.available = q_decode(channel.rx, wire, Q_HEADER+body, channel.decoded);
            if (!channel.available) return -1;
            int64_t second = now_ms()/1000;
            if (second != channel.second) {
                channel.second = second;
                channel.records = channel.bytes = 0;
            }
            channel.bytes += channel.available;
            if (++channel.records > 65536 || channel.bytes > (256u << 20)) return -1;
            channel.pos = 0;
        }
        size_t k = n < channel.available ? n : channel.available;
        memcpy(dst, channel.decoded + channel.pos, k);
        dst += k;
        n -= k;
        channel.pos += k;
        channel.available -= k;
    }
    return 0;
}

static int write_full(int s, const void *buf, size_t n)
{
    if (!tunnel_method) return raw_write(s, buf, n);
    const uint8_t *src = buf;
    int64_t deadline = now_ms() + 5000;
    while (n) {
        size_t block = n < Q_BLOCK ? n : Q_BLOCK;
        size_t wire = q_encode(channel.tx, src, block, channel.wire_out);
        if (!wire || transfer(s, channel.wire_out, wire, 1, deadline)) return -1;
        src += block;
        n -= block;
    }
    return 0;
}

/* ---------- devices ---------- */

typedef struct {
    int fd;
    int busnum, devnum, speed;
    char busid[32], path[256];
    uint16_t vid, pid, bcd;
    uint8_t cls, sub, proto, cfgval, numcfg;
    int numif;
    uint8_t ifnum[MAX_IF], if_cls[MAX_IF], if_sub[MAX_IF], if_proto[MAX_IF];
    uint8_t eptype[32];            /* usbdevfs URB type per endpoint, index = num | (in ? 16 : 0) */
    uint8_t *desc;
    int desclen;
} usbdev;

static int ep_index(int addr) { return (addr & 0x0f) | ((addr & 0x80) ? 16 : 0); }

static void parse_desc(usbdev *d)
{
    const uint8_t *b = d->desc;
    int pos = 0, active = 0, first_cfg = 1;
    static const uint8_t xfer_to_urb[4] = {
        USBDEVFS_URB_TYPE_CONTROL, USBDEVFS_URB_TYPE_ISO,
        USBDEVFS_URB_TYPE_BULK, USBDEVFS_URB_TYPE_INTERRUPT };

    d->numif = 0;
    memset(d->eptype, EP_UNKNOWN, sizeof(d->eptype));
    while (pos + 2 <= d->desclen) {
        int len = b[pos], type = b[pos + 1];
        if (len < 2 || pos + len > d->desclen) break;
        if (type == 1 && len >= 18) {
            d->bcd = b[pos + 12] | b[pos + 13] << 8;
            d->vid = b[pos + 8] | b[pos + 9] << 8;
            d->pid = b[pos + 10] | b[pos + 11] << 8;
            d->cls = b[pos + 4]; d->sub = b[pos + 5]; d->proto = b[pos + 6];
            d->numcfg = b[pos + 17];
        } else if (type == 2 && len >= 9) {
            /* unconfigured device: describe the first configuration */
            active = (b[pos + 5] == d->cfgval) || (d->cfgval == 0 && first_cfg);
            first_cfg = 0;
        } else if (type == 4 && len >= 9 && active) {
            if (b[pos + 3] == 0 && d->numif < MAX_IF) {
                d->ifnum[d->numif] = b[pos + 2];
                d->if_cls[d->numif] = b[pos + 5];
                d->if_sub[d->numif] = b[pos + 6];
                d->if_proto[d->numif] = b[pos + 7];
                d->numif++;
            }
        } else if (type == 5 && len >= 7 && active) {
            d->eptype[ep_index(b[pos + 2])] = xfer_to_urb[b[pos + 3] & 3];
        }
        pos += len;
    }
}

#ifdef __ANDROID__
static int get_active_config(int fd)
{
    uint8_t v = 0;
    struct usbdevfs_ctrltransfer ct = {
        .bRequestType = 0x80, .bRequest = 8, .wValue = 0, .wIndex = 0,
        .wLength = 1, .timeout = 1000, .data = &v };
    return ioctl(fd, USBDEVFS_CONTROL, &ct) == 1 ? v : -1;
}

#endif

static void claim_all(usbdev *d)
{
    for (int i = 0; i < d->numif; i++) {
        unsigned int n = d->ifnum[i];
        struct usbdevfs_ioctl dc = { .ifno = n, .ioctl_code = USBDEVFS_DISCONNECT, .data = NULL };
        ioctl(d->fd, USBDEVFS_IOCTL, &dc);          /* detach kernel driver, ok to fail */
        if (ioctl(d->fd, USBDEVFS_CLAIMINTERFACE, &n) < 0)
            logmsg("claim interface %u failed: %s", n, strerror(errno));
    }
}

static void release_all(usbdev *d)
{
    for (int i = 0; i < d->numif; i++) {
        unsigned int n = d->ifnum[i];
        ioctl(d->fd, USBDEVFS_RELEASEINTERFACE, &n);
    }
}

/* 312-byte usbip_usb_device */
static void pack_device(uint8_t *p, const usbdev *d)
{
    memset(p, 0, 312);
    strncpy((char *)p, d->path, 255);
    strncpy((char *)p + 256, d->busid, 31);
    put32(p + 288, d->busnum);
    put32(p + 292, d->devnum);
    put32(p + 296, d->speed);
    put16(p + 300, d->vid);
    put16(p + 302, d->pid);
    put16(p + 304, d->bcd);
    p[306] = d->cls; p[307] = d->sub; p[308] = d->proto;
    p[309] = d->cfgval; p[310] = d->numcfg; p[311] = d->numif;
}

/* ---------- URB forwarding ---------- */

typedef struct uctx {
    struct uctx *next;
    uint32_t seq, client_npk, unlink_seq;
    int dir_in, type, unlinked, length, failure;
    int npk, nurbs, remaining;
    uint32_t *iso_off;              /* offsets as sent by the client */
    struct usbdevfs_urb **urbs;
    uint8_t *buf;
} uctx;

typedef struct {
    int sock, fd;
    usbdev *d;
    pthread_mutex_t send_lock, list_lock, completion_lock;
    uctx *pending;
    int npending;
    atomic_int alive;
    size_t queued;
    unsigned long n_sub;

} conn_t;

static void free_ctx(uctx *x)
{
    for (int i = 0; x->urbs && i < x->nurbs; i++) free(x->urbs[i]);
    free(x->urbs);
    free(x->iso_off);
    free(x->buf);
    free(x);
}

static void send_locked(conn_t *c, const uint8_t *m, size_t n)
{
    pthread_mutex_lock(&c->send_lock);
    if (c->alive && write_full(c->sock, m, n) < 0) {
        c->alive = 0;
        shutdown(c->sock, SHUT_RDWR);
    }
    pthread_mutex_unlock(&c->send_lock);
}

static void send_simple_ret(conn_t *c, uint32_t seq, int status, uint32_t npk)
{
    uint8_t m[48] = {0};
    put32(m, RET_SUBMIT);
    put32(m + 4, seq);
    put32(m + 20, (uint32_t)status);
    put32(m + 32, npk);
    send_locked(c, m, sizeof(m));
}

static void send_ret_unlink(conn_t *c, uint32_t seq, int status)
{
    uint8_t m[48] = {0};
    put32(m, RET_UNLINK);
    put32(m + 4, seq);
    put32(m + 20, (uint32_t)status);
    send_locked(c, m, sizeof(m));
}

static void send_ret_submit(conn_t *c, uctx *x)
{
    int status = x->failure, actual = 0, errors = 0, start_frame = x->urbs[0]->start_frame;
    size_t datalen = 0;

    for (int i = 0; i < x->nurbs; i++) {
        struct usbdevfs_urb *u = x->urbs[i];
        if (!status && u->status) status = u->status;
        if (x->type == USBDEVFS_URB_TYPE_ISO) {
            if (u->error_count > 0 && u->error_count <= USBFS_ISO_MAX) errors += u->error_count;
            for (int k = 0; k < u->number_of_packets; k++) {
                struct usbdevfs_iso_packet_desc *f = &u->iso_frame_desc[k];
                if (f->actual_length > f->length) goto fail;
                actual += f->actual_length;
            }
        } else {
            if (u->actual_length > x->length) goto fail;
            actual = u->actual_length > 0 ? u->actual_length : 0;
        }
    }
    if (x->dir_in) datalen = actual;

    size_t total = 48 + datalen + (size_t)x->npk * 16;
    uint8_t *m = malloc(total);
    if (!m) goto fail;
    memset(m, 0, 48);
    put32(m, RET_SUBMIT);
    put32(m + 4, x->seq);
    put32(m + 20, (uint32_t)status);
    put32(m + 24, (uint32_t)actual);
    put32(m + 28, (uint32_t)start_frame);
    put32(m + 32, x->type == USBDEVFS_URB_TYPE_ISO ? (uint32_t)x->npk : x->client_npk);
    put32(m + 36, (uint32_t)errors);

    uint8_t *p = m + 48;
    if (x->type == USBDEVFS_URB_TYPE_ISO) {
        /* IN data is sent packed: each packet's actual bytes back to back */
        uint8_t *descs = m + 48 + datalen;
        int pk = 0;
        for (int i = 0; i < x->nurbs; i++) {
            struct usbdevfs_urb *u = x->urbs[i];
            uint8_t *src = u->buffer;
            for (int k = 0; k < u->number_of_packets; k++, pk++) {
                struct usbdevfs_iso_packet_desc *f = &u->iso_frame_desc[k];
                if (x->dir_in) { memcpy(p, src, f->actual_length); p += f->actual_length; }
                put32(descs + pk * 16, x->iso_off[pk]);
                put32(descs + pk * 16 + 4, f->length);
                put32(descs + pk * 16 + 8, f->actual_length);
                put32(descs + pk * 16 + 12, (uint32_t)f->status);
                src += f->length;
            }
        }
    } else if (datalen) {
        memcpy(p, x->buf + (x->type == USBDEVFS_URB_TYPE_CONTROL ? 8 : 0), datalen);
    }
    send_locked(c, m, total);
    free(m);
    return;
fail:
    c->alive = 0;
    shutdown(c->sock, SHUT_RDWR);
}

/* Control requests the host side must perform itself instead of forwarding. */
static int intercept_control(conn_t *c, const uint8_t *s, int *status)
{
    usbdev *d = c->d;
    uint16_t wValue = s[2] | s[3] << 8, wIndex = s[4] | s[5] << 8;

    if (s[0] == 0x00 && s[1] == 9) {                       /* SET_CONFIGURATION */
        if (wValue > 255 || wIndex || s[6] || s[7]) { *status = -EINVAL; return 1; }
        release_all(d);
        unsigned int cfg = wValue;
        *status = ioctl(d->fd, USBDEVFS_SETCONFIGURATION, &cfg) < 0 ? -errno : 0;
        if (!*status) d->cfgval = wValue;
        parse_desc(d);
        claim_all(d);
        logmsg("SET_CONFIGURATION %u -> %d", wValue, *status);
        return 1;
    }
    if (s[0] == 0x01 && s[1] == 11) {                      /* SET_INTERFACE */
        if (wValue > 255 || wIndex > 255 || s[6] || s[7]) { *status = -EINVAL; return 1; }
        struct usbdevfs_setinterface si = { .interface = wIndex, .altsetting = wValue };
        *status = ioctl(d->fd, USBDEVFS_SETINTERFACE, &si) < 0 ? -errno : 0;
        logmsg("SET_INTERFACE if=%u alt=%u -> %d", wIndex, wValue, *status);
        return 1;
    }
    if (s[0] == 0x02 && s[1] == 1 && wValue == 0) {        /* CLEAR_FEATURE(ENDPOINT_HALT) */
        unsigned int ep = wIndex;
        *status = ioctl(d->fd, USBDEVFS_CLEAR_HALT, &ep) < 0 ? -errno : 0;
        return 1;
    }
    if (s[0] == 0x23 && s[1] == 3 && wValue == 4) {        /* hub SET_FEATURE(PORT_RESET) */
        *status = 0;                                       /* resetting would re-enumerate; ignore */
        return 1;
    }
    return 0;
}

static int handle_submit(conn_t *c, const uint8_t *h)
{
    usbdev *d = c->d;
    uint32_t seq = get32(h + 4), dir_in = get32(h + 12) == 1, ep = get32(h + 16);
    uint32_t flags = get32(h + 20), npk_raw = get32(h + 32);
    int32_t len = (int32_t)get32(h + 24);
    const uint8_t *setup = h + 40;

    if (len < 0 || len > MAX_XFER) { logmsg("bad transfer length %d", len); return -1; }

    if (ep > 15 || get32(h + 12) > 1) return -1;
    pthread_mutex_lock(&c->list_lock);
    int reject = !c->alive || c->npending >= 128 || c->queued + len > (32u << 20);
    for (uctx *q = c->pending; q; q = q->next)
        if (q->seq == seq || (q->unlinked && q->unlink_seq == seq)) reject = 1;
    pthread_mutex_unlock(&c->list_lock);
    if (reject) return -1;

    int type = ep == 0 ? USBDEVFS_URB_TYPE_CONTROL : d->eptype[ep_index(ep | (dir_in ? 0x80 : 0))];
    if (type == EP_UNKNOWN || (ep && type == USBDEVFS_URB_TYPE_CONTROL)) return -1;
    if (!ep && ((setup[6] | setup[7] << 8) != len ||
                (len && (setup[0] >> 7) != dir_in))) return -1;
    int iso = type == USBDEVFS_URB_TYPE_ISO;
    // Some clients use -1 for a non-isochronous transfer.
    if (!iso && npk_raw != 0 && npk_raw != UINT32_MAX) return -1;
    int npk = iso ? (int)npk_raw : 0;
    if (iso && (npk <= 0 || npk > MAX_ISO_PKTS)) { logmsg("bad iso packet count %d", npk); return -1; }

    uctx *x = calloc(1, sizeof(*x));
    if (!x) return -1;
    x->length = len;
    int hdr = type == USBDEVFS_URB_TYPE_CONTROL ? 8 : 0;
    x->buf = calloc(1, hdr + len + 1);
    if (!x->buf) { free_ctx(x); return -1; }
    x->seq = seq; x->client_npk = npk_raw; x->dir_in = dir_in; x->type = type; x->npk = npk;
    if (hdr) memcpy(x->buf, setup, 8);
    if (!dir_in && len > 0 && read_full(c->sock, x->buf + hdr, len) < 0) { free_ctx(x); return -1; }

    uint32_t *lens = NULL;
    if (iso) {
        uint8_t *raw = malloc(npk * 16);
        x->iso_off = malloc(npk * sizeof(uint32_t));
        lens = malloc(npk * sizeof(uint32_t));
        if (!raw || !lens || !x->iso_off || read_full(c->sock, raw, npk * 16) < 0) { free(raw); free(lens); free_ctx(x); return -1; }
        uint32_t end = 0, sum = 0;
        for (int i = 0; i < npk; i++) {
            x->iso_off[i] = get32(raw + i * 16);
            lens[i] = get32(raw + i * 16 + 4);
            uint32_t off = x->iso_off[i], n = lens[i];
            // Allow gaps, but never overlap. Subtract before adding.
            if (off < end || off > (uint32_t)len || n > (uint32_t)len - off ||
                n > (uint32_t)len - sum || n > 49152) {
                free(raw); free(lens); free_ctx(x); return -1;
            }
            end = off + n;
            sum += n;
        }
        free(raw);
        if (!dir_in) {
            /* OUT data arrives as the full buffer; repack contiguously for usbdevfs */
            uint8_t *packed = malloc(len + 1);
            if (!packed) { free(lens); free_ctx(x); return -1; }
            size_t o = 0;
            for (int i = 0; i < npk; i++) {
                memcpy(packed + o, x->buf + x->iso_off[i], lens[i]);
                o += lens[i];
            }
            free(x->buf);
            x->buf = packed;
        }
    }

    if (type == USBDEVFS_URB_TYPE_CONTROL) {
        int st;
        if (intercept_control(c, setup, &st)) {
            send_simple_ret(c, seq, st, npk_raw);
            free_ctx(x);
            return 0;
        }
    }

    unsigned int uflags = 0;
    if ((flags & 0x1) && dir_in) uflags |= USBDEVFS_URB_SHORT_NOT_OK;
    if (flags & 0x40) uflags |= USBDEVFS_URB_ZERO_PACKET;
    if (iso) uflags |= USBDEVFS_URB_ISO_ASAP;

    x->nurbs = iso ? (npk + USBFS_ISO_MAX - 1) / USBFS_ISO_MAX : 1;
    x->urbs = calloc(x->nurbs, sizeof(*x->urbs));
    if (!x->urbs) { free(lens); free_ctx(x); return -1; }
    size_t boff = 0;
    for (int i = 0; i < x->nurbs; i++) {
        int n = iso ? (npk - i * USBFS_ISO_MAX < USBFS_ISO_MAX ? npk - i * USBFS_ISO_MAX : USBFS_ISO_MAX) : 0;
        struct usbdevfs_urb *u = calloc(1, sizeof(*u) + n * sizeof(struct usbdevfs_iso_packet_desc));
        if (!u) { free(lens); free_ctx(x); return -1; }
        u->type = type;
        u->endpoint = type == USBDEVFS_URB_TYPE_CONTROL ? 0 : (ep | (dir_in ? 0x80 : 0));
        u->flags = uflags;
        u->usercontext = x;
        if (iso) {
            int bl = 0;
            for (int k = 0; k < n; k++) {
                u->iso_frame_desc[k].length = lens[i * USBFS_ISO_MAX + k];
                bl += u->iso_frame_desc[k].length;
            }
            u->number_of_packets = n;
            u->buffer = x->buf + boff;
            u->buffer_length = bl;
            boff += bl;
        } else {
            u->buffer = x->buf;
            u->buffer_length = hdr + len;
        }
        x->urbs[i] = u;
    }
    free(lens);

    pthread_mutex_lock(&c->list_lock);
    if (!c->alive) { pthread_mutex_unlock(&c->list_lock); free_ctx(x); return -1; }
    x->next = c->pending; c->pending = x; c->npending++;
    int submitted = 0, err = 0;
    for (int i = 0; i < x->nurbs; i++) {
        if (ioctl(c->fd, USBDEVFS_SUBMITURB, x->urbs[i]) < 0) { err = -errno; break; }
        submitted++;
    }
    x->remaining = submitted;
    x->failure = err;
    if (submitted) c->queued += len;
    for (int i = submitted; i < x->nurbs; i++) {
        x->urbs[i]->status = err;
        for (int k = 0; k < x->urbs[i]->number_of_packets; k++)
            x->urbs[i]->iso_frame_desc[k].status = err;
    }
    c->n_sub++;
    if (c->n_sub <= 10 && ep != 0)
        logmsg("submit #%lu ep%02x type %d len %d npk %d", c->n_sub, ep | (dir_in ? 0x80 : 0), type, len, npk);
    if (submitted == 0) {
        c->pending = x->next; c->npending--;
        pthread_mutex_unlock(&c->list_lock);
        logmsg("submit ep%02x type %d failed: %s", ep | (dir_in ? 0x80 : 0), type, strerror(-err));
        if (err == -ENODEV) { free_ctx(x); return -1; }
        send_ret_submit(c, x);
        free_ctx(x);
        return 0;
    }
    if (submitted < x->nurbs) {
        /* partial iso submit: cancel what went out, the reaped status reports the failure */
        for (int i = 0; i < submitted; i++) ioctl(c->fd, USBDEVFS_DISCARDURB, x->urbs[i]);
    }
    pthread_mutex_unlock(&c->list_lock);
    return 0;
}

static void handle_unlink(conn_t *c, const uint8_t *h)
{
    uint32_t seq = get32(h + 4), target = get32(h + 20);
    // A late unlink must not overtake the response of an already reaped URB.
    pthread_mutex_lock(&c->completion_lock);
    int found = 0;
    pthread_mutex_lock(&c->list_lock);
    for (uctx *x = c->pending; x; x = x->next) {
        if (x->seq == target && !x->unlinked) {
            x->unlinked = 1;
            x->unlink_seq = seq;
            for (int i = 0; i < x->nurbs; i++) ioctl(c->fd, USBDEVFS_DISCARDURB, x->urbs[i]);
            found = 1;
            break;
        }
    }
    pthread_mutex_unlock(&c->list_lock);
    if (!found) send_ret_unlink(c, seq, 0);
    pthread_mutex_unlock(&c->completion_lock);
}

static void on_reaped(conn_t *c, struct usbdevfs_urb *u)
{
    uctx *x = u->usercontext;
    pthread_mutex_lock(&c->list_lock);
    if (--x->remaining > 0) { pthread_mutex_unlock(&c->list_lock); return; }
    for (uctx **pp = &c->pending; *pp; pp = &(*pp)->next)
        if (*pp == x) { c->queued -= x->length; *pp = x->next; c->npending--; break; }
    pthread_mutex_unlock(&c->list_lock);

    if (x->unlinked) send_ret_unlink(c, x->unlink_seq, -ECONNRESET);
    else send_ret_submit(c, x);
    free_ctx(x);
}

static void *reaper_thread(void *arg)
{
    conn_t *c = arg;
    while (c->alive) {
        struct pollfd p = { .fd = c->fd, .events = POLLOUT };
        int r = poll(&p, 1, 100);
        if (r < 0 && errno == EINTR) continue;
        if (r < 0 || (p.revents & (POLLERR | POLLHUP | POLLNVAL))) break;
        if (!r) continue;
        while (c->alive) {
            struct usbdevfs_urb *u = NULL;
            if (ioctl(c->fd, USBDEVFS_REAPURBNDELAY, &u) < 0) {
                if (errno == EAGAIN || errno == EINTR) break;
                goto done;
            }
            pthread_mutex_lock(&c->completion_lock);
            on_reaped(c, u);
            pthread_mutex_unlock(&c->completion_lock);
        }
    }
done:
    c->alive = 0;
    shutdown(c->sock, SHUT_RDWR);
    return NULL;
}

static void run_attached(int sock, usbdev *d)
{
    conn_t c = { .sock = sock, .fd = d->fd, .d = d, .alive = 1 };
    pthread_mutex_init(&c.send_lock, NULL);
    pthread_mutex_init(&c.list_lock, NULL);
    pthread_mutex_init(&c.completion_lock, NULL);
    claim_all(d);

    unsigned long n_submit = 0;
    pthread_t reaper;
    if (pthread_create(&reaper, NULL, reaper_thread, &c)) goto cleanup;

    uint8_t h[48];
    struct timespec now;
    time_t second = 0;
    unsigned commands = 0;
    while (c.alive) {
        if (read_full(sock, h, sizeof(h)) < 0) break;
        if (clock_gettime(CLOCK_MONOTONIC, &now)) break;
        if (second != now.tv_sec) { second = now.tv_sec; commands = 0; }
        if (++commands > 16384) break;
        if (get32(h + 12) > 1 || get32(h + 16) > 15) break;
        uint32_t cmd = get32(h);
        if (cmd == CMD_SUBMIT) {
            if (handle_submit(&c, h) < 0) break;
            n_submit++;
        } else if (cmd == CMD_UNLINK) {
            handle_unlink(&c, h);
        } else {
            logmsg("unknown command %u", cmd);
            break;
        }
    }
    c.alive = 0;
    shutdown(sock, SHUT_RDWR);
    pthread_join(reaper, NULL);
cleanup:
    // No reaper or submitter can touch the list now. Close the last USB fd
    // before freeing any storage which was passed to usbfs.
    for (uctx *x = c.pending; x; x = x->next)
        for (int i = 0; i < x->nurbs; i++) ioctl(c.fd, USBDEVFS_DISCARDURB, x->urbs[i]);
    release_all(d);
    close(d->fd);
    d->fd = -1;
    while (c.pending) {
        uctx *x = c.pending;
        c.pending = x->next;
        free_ctx(x);
    }
    pthread_mutex_destroy(&c.send_lock);
    pthread_mutex_destroy(&c.list_lock);
    pthread_mutex_destroy(&c.completion_lock);
    logmsg("%s: detached (%lu transfers)", d->busid, n_submit);
}

/* One worker owns the listening socket and the sole USB session.
 * Only the service's serial executor calls start/stop. */
static usbdev device;
static int listener = -1, client = -1;
static struct in_addr allowed;
static pthread_mutex_t sockets = PTHREAD_MUTEX_INITIALIZER;
static pthread_t worker;
static atomic_int state;
static int started;
static int paired;

static int parse_pc(const char *ip, struct in_addr *out)
{
    if (!ip || inet_pton(AF_INET, ip, out) != 1) return 0;
    unsigned first = ntohl(out->s_addr) >> 24;
    return first && first != 127 && first < 224;
}

static int serve(int s, usbdev *d)
{
    uint8_t h[8];
    struct timeval limit = { .tv_sec = 5 };
    if (setsockopt(s, SOL_SOCKET, SO_RCVTIMEO, &limit, sizeof(limit)) ||
        setsockopt(s, SOL_SOCKET, SO_SNDTIMEO, &limit, sizeof(limit))) return 0;
    if (read_full(s, h, 8) || get16(h) != USBIP_VERSION || get32(h + 4)) return 0;
    uint8_t m[12 + 312 + 4 * MAX_IF] = {0};
    put16(m, USBIP_VERSION);
    if (get16(h + 2) == OP_REQ_DEVLIST) {
        put16(m + 2, OP_REP_DEVLIST);
        put32(m + 8, 1);
        pack_device(m + 12, d);
        for (int i = 0; i < d->numif; i++) {
            uint8_t *p = m + 324 + 4 * i;
            p[0] = d->if_cls[i]; p[1] = d->if_sub[i]; p[2] = d->if_proto[i];
        }
        write_full(s, m, 324 + 4 * d->numif);
    } else if (get16(h + 2) == OP_REQ_IMPORT) {
        char busid[33] = {0};
        if (read_full(s, busid, 32)) return 0;
        put16(m + 2, OP_REP_IMPORT);
        if (strcmp(busid, d->busid)) {
            put32(m + 4, 1);
            write_full(s, m, 8);
            return 0;
        }
        pack_device(m + 8, d);
        if (write_full(s, m, 320)) return 0;
        int one = 1, idle = 15, interval = 5, probes = 3;
        setsockopt(s, IPPROTO_TCP, TCP_NODELAY, &one, sizeof(one));
        setsockopt(s, SOL_SOCKET, SO_KEEPALIVE, &one, sizeof(one));
        setsockopt(s, IPPROTO_TCP, TCP_KEEPIDLE, &idle, sizeof(idle));
        setsockopt(s, IPPROTO_TCP, TCP_KEEPINTVL, &interval, sizeof(interval));
        setsockopt(s, IPPROTO_TCP, TCP_KEEPCNT, &probes, sizeof(probes));
        channel.idle_ms = 120000;
        limit.tv_sec = 120;
        setsockopt(s, SOL_SOCKET, SO_RCVTIMEO, &limit, sizeof(limit));
        int listening = 1;
        if (atomic_compare_exchange_strong(&state, &listening, 2)) run_attached(s, d);
        return 1;
    }
    return 0;
}

static int session(int s, usbdev *d)
{
    if (!tunnel_method) return serve(s, d);
    int one = 1;
    setsockopt(s, IPPROTO_TCP, TCP_NODELAY, &one, sizeof(one));
    channel.idle_ms = 5000;
    channel.rx = q_new(tunnel_method, 0);
    channel.tx = q_new(tunnel_method, 1);
    int imported = channel.rx && channel.tx && serve(s, d);
    q_free(channel.rx);
    q_free(channel.tx);
    memset(&channel, 0, sizeof(channel));
    return imported;
}

static void *accept_thread(void *unused)
{
    (void)unused;
    while (state == 1) {
        struct sockaddr_in peer = {0};
        socklen_t len = sizeof(peer);
        int s = accept(listener, (struct sockaddr *)&peer, &len);
        if (s < 0) {
            if (errno == EINTR || errno == ECONNABORTED) continue;
            break;
        }
        // TCP accept supplies the peer address. Reject before reading even one byte.
        if (peer.sin_family != AF_INET || peer.sin_addr.s_addr != allowed.s_addr) {
            close(s);
            continue;
        }
        pthread_mutex_lock(&sockets);
        if (!state) { pthread_mutex_unlock(&sockets); close(s); break; }
        client = s;
        pthread_mutex_unlock(&sockets);
        int imported = session(s, &device);
        pthread_mutex_lock(&sockets);
        client = -1;
        close(s);
        pthread_mutex_unlock(&sockets);
        if (imported) break;
    }
    pthread_mutex_lock(&sockets);
    state = 0;
    close(listener);
    listener = -1;
    pthread_mutex_unlock(&sockets);
    return NULL;
}

static void stop_server(void)
{
    if (!started) return;
    pthread_mutex_lock(&sockets);
    state = 0;
    if (listener >= 0) shutdown(listener, SHUT_RDWR);
    if (client >= 0) shutdown(client, SHUT_RDWR);
    pthread_mutex_unlock(&sockets);
    if (!paired) pthread_join(worker, NULL);
    paired = 0;
    if (device.fd >= 0) close(device.fd);
    free(device.desc);
    started = 0;
}

static int start_server(usbdev *d, const char *pc, uint16_t port, const char *local)
{
    struct sockaddr_in addr = { .sin_family = AF_INET, .sin_port = htons(port) };
    if (!local || inet_pton(AF_INET, local, &addr.sin_addr) != 1 || !addr.sin_addr.s_addr)
        return 0;
    if (started || !parse_pc(pc, &allowed) || d->vid != 0xbb4 || d->pid != 0x321 || !d->numif)
        return 0;
    int s = socket(AF_INET, SOCK_STREAM, 0);
    if (s < 0) return 0;
    int one = 1;
    setsockopt(s, SOL_SOCKET, SO_REUSEADDR, &one, sizeof(one));
    if (bind(s, (struct sockaddr *)&addr, sizeof(addr)) || listen(s, 2)) {
        close(s);
        return 0;
    }
    listener = s;
    device = *d;
    state = 1;
    if (pthread_create(&worker, NULL, accept_thread, NULL)) {
        state = 0;
        close(s);
        listener = -1;
        return 0;
    }
    started = 1;
    return 1;
}

#ifdef __ANDROID__
JNIEXPORT jboolean JNICALL Java_com_questusbip_Native_start(
        JNIEnv *env, jclass cls, jint fd, jbyteArray desc, jstring name, jstring pc, jint method, jstring local, jboolean authenticated)
{
    if (!local || method < 0 || method > 2) return JNI_FALSE;
    if (!desc || !name || !pc || fd < 0 || started) return JNI_FALSE;
    usbdev d = { .desclen = (*env)->GetArrayLength(env, desc) };
    if (d.desclen < 18 || d.desclen > (1 << 20)) return JNI_FALSE;
    const char *path = (*env)->GetStringUTFChars(env, name, NULL);
    if (!path) return JNI_FALSE;
    snprintf(d.path, sizeof(d.path), "%s", path);
    (*env)->ReleaseStringUTFChars(env, name, path);
    if (sscanf(d.path, "/dev/bus/usb/%d/%d", &d.busnum, &d.devnum) != 2) return JNI_FALSE;
    snprintf(d.busid, sizeof(d.busid), "%d-%d", d.busnum, d.devnum);
    d.desc = malloc(d.desclen);
    if (!d.desc) return JNI_FALSE;
    (*env)->GetByteArrayRegion(env, desc, 0, d.desclen, (jbyte *)d.desc);
    if ((*env)->ExceptionCheck(env)) { free(d.desc); return JNI_FALSE; }
    int cfg = get_active_config(fd);
    d.cfgval = cfg > 0 ? cfg : 0;
    int speed = ioctl(fd, USBDEVFS_GET_SPEED, 0);
    d.speed = speed > 0 ? speed : 3;
    parse_desc(&d);
    if (authenticated) {
        // No native TCP listener. Only a private socketpair from the TLS
        // worker can enter session(), serialized with start and stop.
        if (d.vid != 0xbb4 || d.pid != 0x321 || !d.numif || (d.fd = dup(fd)) < 0) {
            free(d.desc);
            return JNI_FALSE;
        }
        device = d;
        tunnel_method = method;
        paired = started = 1;
        state = 1;
        return JNI_TRUE;
    }
    const char *ip = (*env)->GetStringUTFChars(env, pc, NULL);
    if (!ip) { free(d.desc); return JNI_FALSE; }
    d.fd = dup(fd);
    tunnel_method = method;
    const char *bind_ip = (*env)->GetStringUTFChars(env, local, NULL);
    int ok = d.fd >= 0 && start_server(&d, ip, method ? 3241 : 3240, bind_ip);
    if (bind_ip) (*env)->ReleaseStringUTFChars(env, local, bind_ip);
    (*env)->ReleaseStringUTFChars(env, pc, ip);
    if (!ok) {
        if (d.fd >= 0) close(d.fd);
        free(d.desc);
    }
    return ok;
}

JNIEXPORT void JNICALL Java_com_questusbip_Native_stop(JNIEnv *env, jclass cls)
{
    stop_server();
}

JNIEXPORT void JNICALL Java_com_questusbip_Native_exchange(JNIEnv *env, jclass cls, jint fd)
{
    if (paired && state == 1 && fd >= 0 && session(fd, &device)) state = 0;
}

JNIEXPORT jint JNICALL Java_com_questusbip_Native_state(JNIEnv *env, jclass cls)
{
    return state;
}
#endif
