// V4L2 capture on a chosen local video node. Never follow symlinks or
// silently move to a second camera. Only bounded, uncompressed YUYV frames.
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <time.h>
#include <unistd.h>
#include <linux/videodev2.h>

typedef struct {
    int fd, streaming;
    unsigned count, width, height, pitch;
    size_t size[4];
    unsigned char *buf[4];
} Camera;

static int control(int fd, unsigned long command, void *arg) {
    int result;
    do { result=ioctl(fd,command,arg); } while (result==-1 && errno==EINTR);
    return result;
}
int haven_camera_permission(int ask) { (void)ask;return 1; }

void haven_camera_close(void *p) {
    Camera *cam=p;
    if (cam->streaming) {
        enum v4l2_buf_type type=V4L2_BUF_TYPE_VIDEO_CAPTURE;
        control(cam->fd,VIDIOC_STREAMOFF,&type);
    }
    for (unsigned i=0;i<cam->count;i++) {
        if (cam->buf[i] && cam->buf[i]!=MAP_FAILED) munmap(cam->buf[i],cam->size[i]);
    }
    if (cam->fd>=0) close(cam->fd);
    free(cam);
}

// Read only kernel metadata in the picker. Opening a node (which can turn
// on a device's status light) is reserved for the chosen camera.
typedef void (*CameraFound)(void *, const char *, const char *);
static void device_key(char key[128], unsigned n, const struct stat *st) {
    snprintf(key,128,"%u:%llu:%llu:%lld:%ld",n,
        (unsigned long long)st->st_rdev,(unsigned long long)st->st_ino,
        (long long)st->st_ctim.tv_sec,st->st_ctim.tv_nsec);
}
void haven_camera_list(void *context, CameraFound report) {
    for (unsigned n=0;n<64;n++) {
        char path[96],key[128],name[256]={0},title[320];
        struct stat st;
        snprintf(path,sizeof(path),"/dev/video%u",n);
        if (lstat(path,&st) || !S_ISCHR(st.st_mode)) continue;
        device_key(key,n,&st);
        snprintf(path,sizeof(path),"/sys/class/video4linux/video%u/name",n);
        FILE *file=fopen(path,"re");
        if (file) {
            if (fgets(name,sizeof(name),file)) name[strcspn(name,"\r\n")]=0;
            fclose(file);
        }
        snprintf(title,sizeof(title),"%s (video%u)",name[0]?name:"Camera",n);
        report(context,key,title);
    }
}
void *haven_camera_open(const char *key) {
    unsigned n=0;
    if (key && (sscanf(key,"%u:",&n)!=1 || n>=64)) return NULL;
    char path[64],current[128];
    snprintf(path,sizeof(path),"/dev/video%u",n);
    struct stat attrs;
    if (lstat(path,&attrs) || !S_ISCHR(attrs.st_mode)) return NULL;
    device_key(current,n,&attrs);
    if (key && strcmp(key,current)) return NULL;
    Camera *cam=calloc(1,sizeof(Camera));
    if (!cam) return NULL;
    cam->fd=open(path,O_RDWR|O_NONBLOCK|O_CLOEXEC|O_NOFOLLOW);
    if (cam->fd<0 || fstat(cam->fd,&attrs) || !S_ISCHR(attrs.st_mode)) goto fail;
    device_key(current,n,&attrs);
    if (key && strcmp(key,current)) goto fail;
    struct v4l2_capability caps={0};
    if (control(cam->fd,VIDIOC_QUERYCAP,&caps)) goto fail;
    unsigned flags=(caps.capabilities & V4L2_CAP_DEVICE_CAPS)?caps.device_caps:caps.capabilities;
    if (!(flags & V4L2_CAP_VIDEO_CAPTURE) || !(flags & V4L2_CAP_STREAMING)) goto fail;
    struct v4l2_format fmt={0};
    fmt.type=V4L2_BUF_TYPE_VIDEO_CAPTURE;
    fmt.fmt.pix.width=640;
    fmt.fmt.pix.height=480;
    fmt.fmt.pix.pixelformat=V4L2_PIX_FMT_YUYV;
    fmt.fmt.pix.field=V4L2_FIELD_ANY;
    if (control(cam->fd,VIDIOC_S_FMT,&fmt) || fmt.fmt.pix.pixelformat!=V4L2_PIX_FMT_YUYV) goto fail;
    cam->width=fmt.fmt.pix.width;cam->height=fmt.fmt.pix.height;cam->pitch=fmt.fmt.pix.bytesperline;
    if (cam->width<2 || (cam->width&1) || cam->height<2 || cam->width>1280 || cam->height>720 ||
        cam->pitch<cam->width*2 || cam->pitch>16384) goto fail;
    struct v4l2_requestbuffers request={0};
    request.type=fmt.type;request.count=3;request.memory=V4L2_MEMORY_MMAP;
    if (control(cam->fd,VIDIOC_REQBUFS,&request) || !request.count || request.count>4) goto fail;
    cam->count=request.count;
    for (unsigned i=0;i<cam->count;i++) {
        struct v4l2_buffer buf={0};
        buf.index=i;buf.type=fmt.type;buf.memory=V4L2_MEMORY_MMAP;
        if (control(cam->fd,VIDIOC_QUERYBUF,&buf) || buf.length>16777216 || buf.length<cam->pitch*cam->height) goto fail;
        cam->size[i]=buf.length;
        cam->buf[i]=mmap(NULL,buf.length,PROT_READ|PROT_WRITE,MAP_SHARED,cam->fd,buf.m.offset);
        if (!cam->buf[i] || cam->buf[i]==MAP_FAILED || control(cam->fd,VIDIOC_QBUF,&buf)) goto fail;
    }
    if (control(cam->fd,VIDIOC_STREAMON,&fmt.type)) goto fail;
    cam->streaming=1;
    return cam;
fail:
    haven_camera_close(cam);
    return NULL;
}

static uint8_t clamp(int v) { return (uint8_t)(v<0 ? 0 : v>255 ? 255 : v); }
static void convert(uint8_t *dest, int y, int u, int v) {
    int l=298*(y-16)+128;
    dest[0]=clamp((l+516*u)/256);
    dest[1]=clamp((l-100*u-208*v)/256);
    dest[2]=clamp((l+409*v)/256);
    dest[3]=255;
}
int haven_camera_read(void *p, uint8_t *dest, size_t cap, uint32_t *width, uint32_t *height) {
    Camera *cam=p;
    if (cap<4*cam->width*cam->height) return -1;
    // Discard any queued stale images, never allow the driver to build a
    // backlog when the CPU is busy encoding another stream.
    struct v4l2_buffer held={0};
    int seen=0;
    for (unsigned i=0;i<cam->count;++i) {
        struct v4l2_buffer next={0};
        next.type=V4L2_BUF_TYPE_VIDEO_CAPTURE;next.memory=V4L2_MEMORY_MMAP;
        if (control(cam->fd,VIDIOC_DQBUF,&next)) {
            if (errno==EAGAIN) break;
            return -1;
        }
        if (next.index>=cam->count || (next.flags & V4L2_BUF_FLAG_ERROR) ||
            next.bytesused<cam->height*cam->pitch || next.bytesused>cam->size[next.index]) return -1;
        if (seen && control(cam->fd,VIDIOC_QBUF,&held)) return -1;
        held=next;seen=1;
    }
    if (!seen) return 0;
    for (unsigned row=0;row<cam->height;row++) {
        const uint8_t *b=cam->buf[held.index]+row*cam->pitch;
        for (unsigned x=0;x<cam->width;x+=2,b+=4,dest+=8) {
            int u=b[1]-128,v=b[3]-128;
            convert(dest,b[0],u,v);
            convert(dest+4,b[2],u,v);
        }
    }
    *width=cam->width;*height=cam->height;
    return control(cam->fd,VIDIOC_QBUF,&held) ? -1 : 1;
}
