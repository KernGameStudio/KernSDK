#pragma once
#include "kern_abi2.h"
/* Builds one ABI 2 frame in a buffer you own. No allocation, no libc.

     static uint32_t memory[2048];
     KernList f;
     kern_list_begin(&f,memory,sizeof(memory));
     kern_list_background(&f,0x10132b);
     kern_list_fill(&f,0,(KernBox){8,8,100,40},0xffda86);
     kern_list_submit(&f,view);

   Paint order is call order. Every call after a failed one is ignored and
   kern_list_submit returns the first error, so one check covers the frame. */
typedef struct {
    uint32_t *data;
    unsigned capacity,bytes;
    int error;
    uint16_t transforms,layers;
} KernList;

/* Optional placement of a draw. A null pointer means KERN_PAINT. */
typedef struct {
    uint16_t layer,transform;
    KernBox clip;
    uint32_t node;
    uint8_t alpha;
} KernPaint;
#define KERN_PAINT ((KernPaint){0,0,{0,0,0,0},0,255})
enum { KERN_ONE=65536 };                         /* 1.0 in 16.16 */

static inline void kern_list_begin(KernList *l,void *memory,unsigned bytes)
{
    *l=(KernList){(uint32_t *)memory,bytes&~3u,0,0,0,0};
    if (!memory || ((uintptr_t)memory&3)) l->error=-22;
}
static inline void *kern_list_push(KernList *l,uint16_t op,unsigned bytes)
{
    if (l->error) return 0;
    if (bytes>65532 || bytes>l->capacity-l->bytes) {l->error=-28;return 0;}
    KernCmd *cmd=(KernCmd *)(l->data+l->bytes/4);
    cmd->op=op;cmd->bytes=(uint16_t)bytes;
    l->bytes+=bytes;
    return cmd;
}
/* Must be the first record. */
static inline void kern_list_background(KernList *l,uint32_t color)
{
    if (!l->error && l->bytes) l->error=-22;
    KernCmdBackground *c=(KernCmdBackground *)kern_list_push(l,KERN_CMD_BACKGROUND,sizeof(*c));
    if (c) c->color=color;
}
/* 16.16 matrix as in KernCmdTransform. Returns the id for KernPaint, 0 on error. */
static inline uint16_t kern_list_transform(KernList *l,const int32_t m[6])
{
    if (!l->error && l->transforms==65535) l->error=-28;
    KernCmdTransform *c=(KernCmdTransform *)kern_list_push(l,KERN_CMD_TRANSFORM,sizeof(*c));
    if (!c) return 0;
    c->id=++l->transforms;c->reserved=0;
    c->a=m[0];c->b=m[1];c->c=m[2];c->d=m[3];c->tx=m[4];c->ty=m[5];
    return c->id;
}
/* Declares an offscreen layer composited here. Returns its id, 0 on error. */
static inline uint16_t kern_list_layer(KernList *l,uint16_t parent,KernBox bounds,uint8_t alpha,uint32_t node)
{
    if (!l->error && l->layers==65535) l->error=-28;
    if (!l->error && parent>l->layers) l->error=-22;
    KernCmdLayer *c=(KernCmdLayer *)kern_list_push(l,KERN_CMD_LAYER,sizeof(*c));
    if (!c) return 0;
    c->id=++l->layers;c->parent=parent;c->bounds=bounds;c->alpha=alpha;
    c->reserved[0]=c->reserved[1]=c->reserved[2]=0;c->node=node;
    return c->id;
}
static inline void kern_list_head(KernDrawHead *h,const KernPaint *p,uint32_t color)
{
    KernPaint paint=p?*p:KERN_PAINT;
    h->layer=paint.layer;h->transform=paint.transform;h->clip=paint.clip;
    h->node=paint.node;h->color=color;h->alpha=paint.alpha;
    h->reserved[0]=h->reserved[1]=h->reserved[2]=0;
}
/* The picture's corners, top left, top right, bottom left, bottom right, in
   16.16 view pixels. */
static inline void kern_list_quad(KernList *l,const KernPaint *p,int32_t texture,KernBox src,const int32_t x[4],const int32_t y[4])
{
    KernCmdQuad *c=(KernCmdQuad *)kern_list_push(l,KERN_CMD_QUAD,sizeof(*c));
    if (!c) return;
    kern_list_head(&c->head,p,0xffffff);
    c->src=src;c->texture=texture;
    for (int i=0;i<4;i++) {c->x[i]=x[i];c->y[i]=y[i];}
}
/* A 3D picture of `count` meshes. Fill in what this leaves at its defaults, and
   every element of the returned draws; 0 on error. */
static inline KernMeshDraw *kern_list_scene(KernList *l,const KernPaint *p,KernBox dst,uint16_t width,uint16_t height,uint16_t count,KernCmdScene **scene)
{
    KernCmdScene *c=(KernCmdScene *)kern_list_push(l,KERN_CMD_SCENE,sizeof(*c)+count*(unsigned)sizeof(KernMeshDraw));
    if (!c) return 0;
    kern_list_head(&c->head,p,0);
    c->dst=dst;c->width=width;c->height=height;c->count=count;c->flags=0;c->top=0;
    c->focal_x=c->focal_y=(float)(width>height?width:height);
    c->near=0.1f;
    c->light[0]=-0.48f;c->light[1]=0.64f;c->light[2]=-0.6f;
    c->ambient=0.35f;
    c->fog=0;c->fog_start=c->fog_end=0;
    if (scene) *scene=c;
    return (KernMeshDraw *)(c+1);
}
/* Rounded corners. The host limits radius to half the shorter side. */
static inline void kern_list_round(KernList *l,const KernPaint *p,KernBox dst,unsigned radius,uint32_t color)
{
    KernCmdFill *c=(KernCmdFill *)kern_list_push(l,KERN_CMD_FILL,sizeof(*c));
    if (!c) return;
    kern_list_head(&c->head,p,color);
    c->dst=dst;c->radius=(uint16_t)(radius>65535?65535:radius);c->reserved=0;
}
static inline void kern_list_fill(KernList *l,const KernPaint *p,KernBox dst,uint32_t color)
{
    kern_list_round(l,p,dst,0,color);
}
/* color only tints A8 textures. */
static inline void kern_list_image(KernList *l,const KernPaint *p,int texture,KernBox dst,KernBox src,uint32_t color)
{
    KernCmdImage *c=(KernCmdImage *)kern_list_push(l,KERN_CMD_IMAGE,sizeof(*c));
    if (!c) return;
    kern_list_head(&c->head,p,color);
    c->dst=dst;c->src=src;c->texture=texture;
}
static inline void kern_list_text_bytes(KernList *l,const KernPaint *p,KernBox dst,unsigned size,int align,
                                        uint32_t color,const char *utf8,unsigned length)
{
    if (!l->error && (length>65000 || size>65535)) l->error=-22;
    KernCmdText *c=(KernCmdText *)kern_list_push(l,KERN_CMD_TEXT,sizeof(*c)+((length+3)&~3u));
    if (!c) return;
    kern_list_head(&c->head,p,color);
    c->dst=dst;c->size=(uint16_t)size;c->length=(uint16_t)length;c->align=(uint8_t)align;
    c->reserved[0]=c->reserved[1]=c->reserved[2]=0;
    char *out=(char *)(c+1);
    unsigned i=0;
    for (;i<length;i++) out[i]=utf8[i];
    for (;i&3;i++) out[i]=0;
}
/* Empty text draws nothing and takes no space. */
static inline void kern_list_text(KernList *l,const KernPaint *p,KernBox dst,unsigned size,int align,
                                  uint32_t color,const char *utf8)
{
    unsigned n=0;
    while (utf8[n]) n++;
    if (n) kern_list_text_bytes(l,p,dst,size,align,color,utf8,n);
}
static inline int kern_list_submit(const KernList *l,int view)
{
    return l->error?l->error:kern_submit(view,l->data,l->bytes);
}
