#include "record.h"
#include <stdlib.h>
#include <string.h>
#include <lz4.h>
#define ZSTD_STATIC_LINKING_ONLY
#include <zstd.h>
#include <zstd_errors.h>
#include "common/xxhash.h"

struct q_codec {
    int method, sender;
    uint32_t seq;
    ZSTD_CCtx *enc;
    ZSTD_DCtx *dec;
};

void q_free(q_codec *c) {
    if (!c) return;
    ZSTD_freeCCtx(c->enc);
    ZSTD_freeDCtx(c->dec);
    free(c);
}

q_codec *q_new(int method, int sender) {
    if (method != 1 && method != 2) return NULL;
    q_codec *c = calloc(1, sizeof(*c));
    if (!c) return NULL;
    c->method = method;
    c->sender = sender;
    if (method == 2) {
        if (sender) c->enc = ZSTD_createCCtx();
        else c->dec = ZSTD_createDCtx();
        if (!c->enc && !c->dec) { q_free(c); return NULL; }
    }
    return c;
}

static void put(uint8_t *p, uint32_t x) {
    p[0] = x >> 24; p[1] = x >> 16; p[2] = x >> 8; p[3] = x;
}
static uint32_t get(const uint8_t *p) {
    return (uint32_t)p[0] << 24 | p[1] << 16 | p[2] << 8 | p[3];
}
static size_t plain(const uint8_t *p) { return get(p+8) >> 16; }
static size_t stored(const uint8_t *p) { return get(p+8) & 65535; }

size_t q_encode(q_codec *c, const uint8_t *src, size_t n, uint8_t *p) {
    if (!c || !c->sender || !n || n > Q_BLOCK) return 0;
    uint8_t *data = p + Q_HEADER;
    size_t size = n;
    if (n >= 64) {
        if (c->method == 1) {
            int k = LZ4_compress_default((const char *)src, (char *)data, (int)n, Q_BLOCK);
            if (k > 0) size = (size_t)k;
        } else {
            size_t k = ZSTD_compressCCtx(c->enc, data, Q_BLOCK, src, n, -1);
            if (!ZSTD_isError(k)) size = k;
            else if (ZSTD_getErrorCode(k) != ZSTD_error_dstSize_tooSmall) return 0;
        }
    }
    if (size >= n || size * 1024 < n) {
        size = n;
        memcpy(data, src, n);
    }
    memcpy(p, "QUSB", 4);
    p[4] = 1; p[5] = (uint8_t)c->method; p[6] = size == n; p[7] = 0;
    put(p+8, (uint32_t)(n << 16 | size));
    put(p+12, c->seq++);
    put(p+16, XXH32(src, n, 0));
    put(p+20, XXH32(data, size, XXH32(p, 20, 0)));
    return Q_HEADER + size;
}

size_t q_body(const q_codec *c, const uint8_t *p) {
    if (!c || c->sender || memcmp(p, "QUSB", 4) || p[4] != 1 || p[5] != c->method ||
        p[6] > 1 || p[7] || get(p+12) != c->seq) return 0;
    size_t n = plain(p), k = stored(p);
    if (!k || k > n || n > Q_BLOCK || n > k * 1024 || (k == n) != p[6]) return 0;
    return k;
}

size_t q_decode(q_codec *c, const uint8_t *p, size_t len, uint8_t *out) {
    if (len <= Q_HEADER || len - Q_HEADER != q_body(c, p)) return 0;
    const uint8_t *data = p + Q_HEADER;
    size_t k = stored(p), n = plain(p);
    if (get(p+20) != XXH32(data, k, XXH32(p, 20, 0))) return 0;
    if (p[6]) memcpy(out, data, n);
    else if (c->method == 1) {
        if (LZ4_decompress_safe((const char *)data, (char *)out, (int)k, (int)n) != (int)n) return 0;
    } else {
        ZSTD_frameHeader h;
        if (ZSTD_getFrameHeader(&h, data, k) || h.frameType != ZSTD_frame ||
            h.frameContentSize != n || h.windowSize > Q_BLOCK || h.dictID ||
            ZSTD_findFrameCompressedSize(data, k) != k ||
            ZSTD_decompressDCtx(c->dec, out, n, data, k) != n) return 0;
    }
    if (XXH32(out, n, 0) != get(p+16)) return 0;
    c->seq++;
    return n;
}
