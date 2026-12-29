// Synthetic data only. Run each method in its own process for peak RSS.
#include "record.h"
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <sys/resource.h>
#include <assert.h>

#define FRAMES 600
#define FRAME_BYTES (400*400*2)
static uint8_t frames[12][FRAME_BYTES], wire[Q_RECORD], restored[Q_BLOCK];
static uint64_t enc[FRAMES], dec[FRAMES];

static uint64_t nanos(clockid_t id) {
    struct timespec ts;
    clock_gettime(id,&ts);
    return ts.tv_sec * 1000000000ULL + ts.tv_nsec;
}
static int compare(const void *x, const void *y) {
    uint64_t a = *(const uint64_t *)x, b = *(const uint64_t *)y;
    return (a>b) - (a<b);
}
static void report(uint64_t *times) {
    uint64_t sum = 0;
    for (int i=0; i<FRAMES; ++i) sum += times[i];
    qsort(times,FRAMES,sizeof(*times),compare);
    printf(" %.2f/%.2f/%.2f", sum/(FRAMES*1000.),times[FRAMES*95/100-1]/1000.,times[FRAMES-1]/1000.);
}
static uint32_t seed = 81273;
static uint8_t noise(void) {
    seed ^= seed << 13; seed ^= seed >> 17; seed ^= seed << 5;
    return (uint8_t)seed;
}

int main(int argc, char **argv) {
    assert(argc==3);
    int method = atoi(argv[1]), randomize = atoi(argv[2]);
    for (int f=0; f<12; ++f) {
        uint8_t *p = frames[f];
        for (int y=0;y<400;y++) for (int x=0;x<400;x+=2) {
            int luma = 40+(x+y+f*4)/5;
            *p++ = luma + (noise() & 3);
            *p++ = 110 + y/20;
            *p++ = luma + (noise() & 3);
            *p++ = 118 + x/20;
        }
        if (randomize) for (int i=0;i<FRAME_BYTES;i++) frames[f][i] = noise();
    }
    q_codec *tx=q_new(method,1), *rx=q_new(method,0);
    assert(!method || (tx && rx));
    uint64_t total=0, cpu=nanos(CLOCK_PROCESS_CPUTIME_ID);
    for (int f=0; f<FRAMES; f++) {
        for (size_t off=0; off<FRAME_BYTES; off+=Q_BLOCK) {
            size_t n = FRAME_BYTES-off < Q_BLOCK ? FRAME_BYTES-off : Q_BLOCK;
            uint8_t *data = frames[f%12]+off;
            uint64_t start=nanos(CLOCK_MONOTONIC);
            size_t k = n;
            if (method) k=q_encode(tx,data,n,wire);
            else memcpy(wire,data,n);
            assert(k);
            uint64_t middle=nanos(CLOCK_MONOTONIC);
            if (method) assert(q_decode(rx,wire,k,restored)==n);
            else memcpy(restored,wire,n);
            enc[f] += middle-start;
            dec[f] += nanos(CLOCK_MONOTONIC)-middle;
            assert(!memcmp(data,restored,n));
            total += k;
        }
    }
    cpu=nanos(CLOCK_PROCESS_CPUTIME_ID)-cpu;
    struct rusage usage;
    getrusage(RUSAGE_SELF,&usage);
    printf("noise=%d method=%d raw=%llu wire=%llu Mbps=%.3f us/frame enc dec",
           randomize,method,(unsigned long long)FRAME_BYTES*FRAMES,(unsigned long long)total,
           (double)total*8*60/FRAMES/1e6);
    report(enc); report(dec);
    printf(" one_core_60fps=%.3f%% peak_RSS=%ld KiB\n",cpu*60.0/FRAMES/1e7,usage.ru_maxrss);
    q_free(tx); q_free(rx);
    return 0;
}
