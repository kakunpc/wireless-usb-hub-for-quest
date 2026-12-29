#include <assert.h>
#include <stdarg.h>
#include <sys/ioctl.h>
static int fake_ioctl(int fd, unsigned long op, ...);
#define ioctl fake_ioctl
#include "../app/src/main/jni/usbip.c"
#undef ioctl

static int submits, discards, fixture;
static int completions[2];
static int fake_ioctl(int fd, unsigned long op, ...)
{
    if (fixture && (op == USBDEVFS_SUBMITURB || op == USBDEVFS_REAPURBNDELAY)) {
        va_list a;
        va_start(a,op);
        if (op == USBDEVFS_SUBMITURB) {
            struct usbdevfs_urb *u=va_arg(a,struct usbdevfs_urb *);
            assert(u->buffer_length==40000);
            if (u->endpoint & 128) memset(u->buffer,0x5a,40000);
            else for (int i=0;i<40000;i++) assert(((uint8_t *)u->buffer)[i]==9);
            u->actual_length=40000;
            assert(send(completions[1],&u,sizeof(u),0)==sizeof(u));
        } else {
            struct usbdevfs_urb **out=va_arg(a,struct usbdevfs_urb **);
            if (recv(fd,out,sizeof(*out),MSG_DONTWAIT)<0) {
                va_end(a);
                usleep(1000);
                errno=EAGAIN;
                return -1;
            }
        }
        va_end(a);
        return 0;
    }
    if (op == USBDEVFS_SUBMITURB && ++submits == 2) { errno = ENOSPC; return -1; }
    if (op == USBDEVFS_DISCARDURB) discards++;
    return 0;
}

static void transfers(void)
{
    int pair[2];
    assert(!socketpair(AF_UNIX, SOCK_STREAM, 0, pair));
    usbdev d = {0};
    memset(d.eptype, EP_UNKNOWN, sizeof(d.eptype));
    d.eptype[17] = d.eptype[1] = USBDEVFS_URB_TYPE_ISO;
    conn_t c = { .sock = pair[0], .d = &d, .alive = 1,
        .completion_lock = PTHREAD_MUTEX_INITIALIZER,
        .send_lock = PTHREAD_MUTEX_INITIALIZER, .list_lock = PTHREAD_MUTEX_INITIALIZER };
    uint8_t h[48] = {0}, frames[129 * 16] = {0}, reply[48 + sizeof(frames)];
    put32(h, CMD_SUBMIT);
    put32(h+12, 1);
    put32(h+16, 1);
    put32(h+24, 129);
    const int offsets[] = {12,16,16,24,32,32};
    const uint32_t bad[] = {2,16,2,MAX_XFER+1,0,MAX_ISO_PKTS+1};
    for (int i = 0; i < 6; ++i) {
        uint8_t tmp[48];
        memcpy(tmp,h,48);
        put32(tmp+32,1);
        put32(tmp+offsets[i],bad[i]);
        assert(handle_submit(&c,tmp) < 0);
    }
    put32(h+32,2);
    put32(frames+4,2);
    uint32_t invalid[][2] = {{1,1},{UINT32_MAX,2},{2,UINT32_MAX},{129,1},{128,2}};
    for (int i = 0; i < 5; ++i) {
        put32(frames+16,invalid[i][0]);
        put32(frames+20,invalid[i][1]);
        assert(!write_full(pair[1],frames,32));
        assert(handle_submit(&c,h) < 0);
    }
    assert(!submits);
    for (int i=0; i<129; i++) {
        put32(frames+i*16,i);
        put32(frames+i*16+4,1);
    }
    put32(h+32,129);
    assert(!write_full(pair[1],frames,sizeof(frames)));
    assert(!handle_submit(&c,h));
    assert(c.npending == 1 && discards == 1 && c.pending->remaining == 1);
    on_reaped(&c,c.pending->urbs[0]);
    assert(!read_full(pair[1],reply,sizeof(reply)));
    assert((int32_t)get32(reply+20) == -ENOSPC && !c.queued);
    put32(h+32,1);
    put32(h+24,1);
    assert(!write_full(pair[1],frames,16));
    assert(!handle_submit(&c,h));
    assert(handle_submit(&c,h) < 0);
    handle_unlink(&c,h);
    on_reaped(&c,c.pending->urbs[0]);
    assert(!read_full(pair[1],reply,48) && get32(reply)==RET_UNLINK);
    assert(!c.npending);
    // The buffer may contain holes. usbfs receives packed packets, but the
    // client must get its original offsets and only actual bytes back.
    put32(h+32,2);
    put32(h+24,8);
    put32(frames+4,3);
    put32(frames+16,6);
    put32(frames+20,2);
    assert(!write_full(pair[1],frames,32));
    assert(!handle_submit(&c,h));
    struct usbdevfs_urb *u = c.pending->urbs[0];
    assert(u->buffer_length == 5);
    memcpy(u->buffer,"abXcd",5);
    u->iso_frame_desc[0].actual_length = 2;
    u->iso_frame_desc[1].actual_length = 2;
    on_reaped(&c,u);
    assert(!read_full(pair[1],reply,84));
    assert(get32(reply+24)==4 && !memcmp(reply+48,"abcd",4));
    assert(get32(reply+68)==6 && get32(reply+76)==2);
    put32(h+12,0);
    assert(!write_full(pair[1],"abcXXXde",8));
    assert(!write_full(pair[1],frames,32));
    assert(!handle_submit(&c,h));
    u = c.pending->urbs[0];
    assert(u->buffer_length==5 && !memcmp(u->buffer,"abcde",5));
    on_reaped(&c,u);
    assert(!read_full(pair[1],reply,80));

    put32(h+16,0);
    put32(h+32,UINT32_MAX);
    assert(handle_submit(&c,h)<0); // wLength mismatch
    h[46] = 8;
    h[40] = 0x80;
    assert(handle_submit(&c,h)<0); // direction mismatch
    put32(h+12,1);
    assert(!handle_submit(&c,h));
    u = c.pending->urbs[0];
    memcpy((char *)u->buffer+8,"test",4);
    u->actual_length = 4;
    on_reaped(&c,u);
    assert(!read_full(pair[1],reply,52) && !memcmp(reply+48,"test",4));
    c.npending = 128;
    assert(handle_submit(&c,h)<0);
    close(pair[0]); close(pair[1]);
}

static int connect_to(struct sockaddr_in addr)
{
    int s = socket(AF_INET, SOCK_STREAM, 0);
    assert(!connect(s,(struct sockaddr *)&addr,sizeof(addr)));
    return s;
}

// Local-only fixture for Rust integration tests, no hardware or production listener.
static int emulate(int method)
{
    tunnel_method = method;
    usbdev d = { .fd=-1, .vid=0xbb4, .pid=0x321, .numif=1, .busid="1-2" };
    d.eptype[1] = d.eptype[17] = USBDEVFS_URB_TYPE_BULK;
    fixture = 1;
    assert(!socketpair(AF_UNIX,SOCK_DGRAM,0,completions));
    d.fd=completions[0];
    int server = socket(AF_INET, SOCK_STREAM, 0);
    struct sockaddr_in addr = { .sin_family=AF_INET, .sin_addr.s_addr=htonl(INADDR_LOOPBACK) };
    socklen_t len = sizeof(addr);
    assert(!bind(server,(struct sockaddr *)&addr,len) && !listen(server,2));
    assert(!getsockname(server,(struct sockaddr *)&addr,&len));
    printf("%d\n",ntohs(addr.sin_port));
    fflush(stdout);
    for (int i=0; i<2; i++) {
        int s = accept(server,NULL,NULL);
        assert(s>=0);
        state=1;
        int imported=session(s,&d);
        assert(imported==i);
        close(s);
    }
    close(completions[1]);
    close(server);
    return 0;
}

static void records(void)
{
    uint8_t data[Q_BLOCK]={0}, out[Q_BLOCK], wire[Q_RECORD];
    for (int method=1;method<=2;method++) {
        q_codec *tx=q_new(method,1), *rx=q_new(method,0);
        assert(tx && rx);
        size_t k=q_encode(tx,data,sizeof(data),wire);
        assert(k>Q_HEADER && k<Q_RECORD && wire[6]==0);
        for (size_t i=0;i<k;i++) {
            wire[i]^=1;
            assert(!q_decode(rx,wire,k,out));
            wire[i]^=1;
        }
        assert(!q_decode(rx,wire,k-1,out));
        assert(q_decode(rx,wire,k,out)==sizeof(data) && !memcmp(data,out,sizeof(data)));
        assert(!q_decode(rx,wire,k,out)); // replay
        q_free(rx); q_free(tx);
    }
}

int main(int argc, char **argv)
{
    alarm(20);
    if (argc==2) return emulate(atoi(argv[1]));
    records();
    transfers();
    struct in_addr ip;
    assert(!parse_pc("0.0.0.0",&ip) && !parse_pc("10.0.0.256",&ip));
    usbdev d = { .fd=-1, .vid=0xbb4, .numif=1, .busid="1-2" };
    assert(!start_server(&d,"10.0.0.1",0,"127.0.0.1"));
    d.pid=0x321;
    assert(!start_server(&d,"",0,"127.0.0.1"));
    assert(!start_server(&d,"10.0.0.1",0,"0.0.0.0"));
    assert(start_server(&d,"10.0.0.1",0,"127.0.0.1"));
    struct sockaddr_in addr = {0};
    socklen_t len = sizeof(addr);
    assert(!getsockname(listener,(struct sockaddr *)&addr,&len));
    addr.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
    int s = connect_to(addr);
    uint8_t data[328] = {0};
    assert(recv(s,data,1,0)<=0);
    close(s);
    stop_server();

    // Exercise the real worker on loopback without permitting loopback in settings.
    for (int i=0;i<3;i++) {
        listener = socket(AF_INET,SOCK_STREAM,0);
        addr.sin_port = 0;
        assert(!bind(listener,(struct sockaddr *)&addr,len) && !listen(listener,2));
        assert(!getsockname(listener,(struct sockaddr *)&addr,&len));
        allowed = addr.sin_addr;
        device = d;
        state = started = 1;
        assert(!pthread_create(&worker,NULL,accept_thread,NULL));
        s = connect_to(addr);
        put16(data,0x110); put16(data+2,OP_REQ_DEVLIST);
        assert(!write_full(s,data,8) && recv(s,data,1,0)<=0);
        close(s);
        s = connect_to(addr);
        put16(data,USBIP_VERSION);
        assert(!write_full(s,data,8) && !read_full(s,data,328));
        assert(get32(data+8)==1);
        close(s);
        s = connect_to(addr);
        if (i != 2) {
            memset(data,0,40);
            put16(data,USBIP_VERSION); put16(data+2,OP_REQ_IMPORT);
            memcpy(data+8,"1-2",3);
            assert(!write_full(s,data,40) && !read_full(s,data,320));
            assert(get16(data+2)==OP_REP_IMPORT);
            if (!i) {
                shutdown(s,SHUT_RDWR);
                while (state) usleep(1000);
            }
        }
        stop_server();
        close(s);
        assert(!state && listener==-1 && client==-1);
    }
}
