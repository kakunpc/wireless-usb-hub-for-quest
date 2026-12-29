#pragma once
#include <stdint.h>
#include <stddef.h>

#define Q_BLOCK 16384
#define Q_HEADER 24
#define Q_RECORD (Q_HEADER + Q_BLOCK)
typedef struct q_codec q_codec;

q_codec *q_new(int method, int sender);
void q_free(q_codec *codec);
// All buffers are caller owned. The sender needs Q_RECORD bytes of output,
// the receiver Q_BLOCK. Inspect only the fixed header before reading the body.
size_t q_encode(q_codec *codec, const uint8_t *src, size_t n, uint8_t *out);
size_t q_body(const q_codec *codec, const uint8_t *header);
size_t q_decode(q_codec *codec, const uint8_t *record, size_t len, uint8_t *out);
