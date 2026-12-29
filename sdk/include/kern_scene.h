#pragma once
#include <stdint.h>
#include <stddef.h>
#include "kern.h"

/* KNS2 read-only wire view. Decode bytewise, including on unaligned buffers.
   Validate application-specific capacities and atlas dimensions before use. */
typedef struct {
    uint16_t id, parent, flags;
    int16_t x, y, dx, dy;
    KernRect src;
    int16_t layer;
} KernSceneRecord;
enum { KERN_SCENE_VELOCITY=1, KERN_SCENE_SPRITE=2 };
static inline uint16_t kern_scene_word(const uint8_t *p) {
    return (uint16_t)(p[0] | ((uint16_t)p[1]<<8));
}
static inline uint32_t kern_scene_long(const uint8_t *p) {
    return kern_scene_word(p) | ((uint32_t)kern_scene_word(p+2)<<16);
}
static inline int kern_scene_count(const uint8_t *p,size_t len) {
    if (!p || len<32 || kern_scene_long(p)!=0x32534e4bu || kern_scene_word(p+4)!=2 ||
        kern_scene_word(p+6)!=32 || kern_scene_long(p+20)!=32) return -22;
    unsigned n=kern_scene_word(p+16);
    if (n>65534 || kern_scene_long(p+24)!=32+24*n || kern_scene_long(p+28)!=32+28*n ||
        len!=32+28*n+12u*kern_scene_word(p+18)) return -22;
    return (int)n;
}
static inline int kern_scene_read(const uint8_t *p,size_t len,unsigned index,KernSceneRecord *out) {
    int count=kern_scene_count(p,len);
    if (!out || count<0 || index>=(unsigned)count) return -22;
    const uint8_t *base=p, *g=p+kern_scene_long(p+24)+index*4;
    unsigned root=kern_scene_word(g),tpl=kern_scene_word(g+2);
    p+=32+index*24;
    KernSceneRecord r={kern_scene_word(p),kern_scene_word(p+2),kern_scene_word(p+4),
        (int16_t)kern_scene_word(p+6),(int16_t)kern_scene_word(p+8),
        (int16_t)kern_scene_word(p+10),(int16_t)kern_scene_word(p+12),
        {(int16_t)kern_scene_word(p+14),(int16_t)kern_scene_word(p+16),kern_scene_word(p+18),kern_scene_word(p+20)},
        (int16_t)kern_scene_word(p+22)};
    if ((r.flags & ~3u) || (r.id && r.id!=index+1) || (!r.id && (r.parent || root)) ||
        r.parent>index || (r.parent && (!kern_scene_word(base+32+(r.parent-1)*24) ||
            kern_scene_word(base+kern_scene_long(base+24)+(r.parent-1)*4)!=root)) ||
        (!root!=!tpl) || root>index+1 || (root && ((root==index+1)!=(r.parent==0) ||
            kern_scene_long(base+kern_scene_long(base+24)+(root-1)*4)!=kern_scene_long(g))) ||
        (!(r.flags & KERN_SCENE_VELOCITY) && (r.dx || r.dy)) ||
        ((r.flags & KERN_SCENE_SPRITE) ? (r.src.x<0 || r.src.y<0 || r.src.x>1023 || r.src.y>1023 || !r.src.w || !r.src.h || r.src.w>1024 || r.src.h>1024)
                                   : (r.src.x || r.src.y || r.src.w || r.src.h || r.layer))) return -22;
    *out=r;
    return 0;
}

typedef struct { uint32_t component; uint16_t version,id; int32_t min,max; int is_signed; } KernField;
/* Table contains the attachment marker (id 0) and persistent fields in ID order. */
static inline int kern_scene_validate(const uint8_t *p,size_t len,uint32_t version,uint32_t hash,
                                    const KernField *fields,size_t size,unsigned width,unsigned height) {
    int n=kern_scene_count(p,len);
    if(n<0 || kern_scene_long(p+8)!=version || kern_scene_long(p+12)!=hash) return -22;
    for(int i=0;i<n;i++) {
        KernSceneRecord r;
        if(kern_scene_read(p,len,(unsigned)i,&r) || (unsigned)r.src.x+r.src.w>width ||
           (unsigned)r.src.y+r.src.h>height) return -22;
    }
    unsigned prev=0;
    uint32_t last=0;
    const uint8_t *q=p+kern_scene_long(p+28);
    while(q<p+len) {
        unsigned row=kern_scene_word(q);
        uint32_t id=kern_scene_long(q+4);
        if(!row || row>(unsigned)n || row<prev || (row==prev && id<=last)) return -22;
        prev=row;
        last=id;
        size_t j=0;
        while(j<size && fields[j].component!=id) j++;
        if(j==size) return -22;
        for(;j<size && fields[j].component==id;j++,q+=12) {
            const KernField *f=fields+j;
            if(q==p+len || kern_scene_word(q)!=row || kern_scene_long(q+4)!=id ||
               kern_scene_word(q+2)!=f->version || kern_scene_word(q+8)!=f->id) return -22;
            int32_t value=kern_scene_word(q+10);
            if(f->is_signed) value=(int16_t)value;
            if(value<f->min || value>f->max) return -22;
        }
    }
    return 0;
}
