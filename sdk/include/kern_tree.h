#pragma once
#include "kern_draw.h"
/* Optional scene tree for guests that want one. It lives entirely in the
   guest: the engine only ever sees a flat list of draws that carry node ids.

     static KernNode nodes[64];
     static KernTree tree;
     kern_tree_init(&tree,nodes,64);
     KernNodeId ui=kern_tree_add(&tree,0,"ui");
     KernNodeId panel=kern_tree_add(&tree,ui,"panel");
     kern_tree_fill(&tree,panel,(KernBox){0,0,120,60},0x292c50);
     kern_tree_get(&tree,panel)->x=40;
     kern_tree_get(&tree,ui)->visible=0;       hides ui and everything below

   Each node names its parent. Position, scale, rotation, visibility and alpha
   are local and inherited. Handles are checked: a removed node's handle never
   reaches the slot's next owner. -13 = stale handle, -28 = full, -40 = cycle. */
typedef uint32_t KernNodeId;                     /* 0 = none / the root */
enum { KERN_NODE_EMPTY, KERN_NODE_FILL, KERN_NODE_IMAGE, KERN_NODE_TEXT };

typedef struct {
    /* Write these freely through kern_tree_get. */
    int32_t x,y;                 /* pixels in the parent's space */
    int32_t scale_x,scale_y;     /* 16.16 */
    int16_t pivot_x,pivot_y;     /* local pixel that scale and rotation keep in place */
    uint16_t angle;              /* 65536 = full turn, clockwise on screen */
    uint8_t visible,alpha;
    uint8_t touch;               /* kern_tree_hit may return this node */
    uint32_t tag;                /* yours: an action, an entity, an index */
    uint32_t color;
    KernBox box;                 /* content rectangle in local pixels */
    uint16_t radius;             /* fill corners; hits still use the rectangle */
    /* Change these through the functions below. */
    uint8_t content,align,live,stale_debug,known_debug;
    int16_t z;
    uint16_t size,generation;
    uint16_t parent,first,next;  /* slot + 1, 0 = none; siblings in paint order */
    KernBox src;
    int32_t texture;
    const char *text,*name;      /* not copied: must outlive the node */
    int32_t world[6];
    uint8_t world_alpha;
} KernNode;

typedef struct {
    KernNode *nodes;
    unsigned capacity,count;
    uint16_t first,free;         /* free slots chain through next */
    uint8_t debug_pending;
} KernTree;

static inline void kern_tree_init(KernTree *t,KernNode *nodes,unsigned capacity)
{
    if (capacity>65534) capacity=65534;
    *t=(KernTree){nodes,capacity,0,0,(uint16_t)(capacity?1:0),0};
    for (unsigned i=0;i<capacity;i++) {
        nodes[i]=(KernNode){0};
        nodes[i].generation=1;
        nodes[i].next=(uint16_t)(i+1<capacity?i+2:0);
    }
}
static inline KernNode *kern_tree_get(const KernTree *t,KernNodeId id)
{
    unsigned slot=id&65535;
    if (!slot || slot>t->capacity) return 0;
    KernNode *n=&t->nodes[slot-1];
    return n->live && n->generation==id>>16?n:0;
}
static inline KernNodeId kern_tree_id(const KernTree *t,const KernNode *n)
{
    return (uint32_t)n->generation<<16 | (uint32_t)(n-t->nodes+1);
}
static inline uint16_t *kern_tree_children(KernTree *t,unsigned parent)
{
    return parent?&t->nodes[parent-1].first:&t->first;
}
static inline void kern_tree_link(KernTree *t,unsigned slot,unsigned parent)
{
    KernNode *n=&t->nodes[slot-1];
    uint16_t *at=kern_tree_children(t,parent);
    /* Equal z keeps insertion order. */
    while (*at && t->nodes[*at-1].z<=n->z) at=&t->nodes[*at-1].next;
    n->parent=(uint16_t)parent;
    n->next=*at;
    *at=(uint16_t)slot;
}
static inline void kern_tree_unlink(KernTree *t,unsigned slot)
{
    uint16_t *at=kern_tree_children(t,t->nodes[slot-1].parent);
    while (*at!=slot) at=&t->nodes[*at-1].next;
    *at=t->nodes[slot-1].next;
}
/* Paint-order successor of a slot (0 = start); 0 at the end. */
static inline unsigned kern_tree_next(const KernTree *t,unsigned slot,int skip_children)
{
    if (!slot) return t->first;
    if (!skip_children && t->nodes[slot-1].first) return t->nodes[slot-1].first;
    while (slot) {
        if (t->nodes[slot-1].next) return t->nodes[slot-1].next;
        slot=t->nodes[slot-1].parent;
    }
    return 0;
}
static inline void kern_tree_mark(KernTree *t,KernNode *n) {n->stale_debug=1;t->debug_pending=1;}

/* parent 0 adds at the root. name is for tools and kern_tree_find. Returns 0
   when the tree is full or the parent is stale. */
static inline KernNodeId kern_tree_add(KernTree *t,KernNodeId parent,const char *name)
{
    unsigned slot=t->free;
    if (!slot || (parent && !kern_tree_get(t,parent))) return 0;
    KernNode *n=&t->nodes[slot-1];
    uint16_t generation=n->generation;
    t->free=n->next;
    *n=(KernNode){.scale_x=KERN_ONE,.scale_y=KERN_ONE,.visible=1,.alpha=255,.live=1,
                  .generation=generation,.name=name};
    kern_tree_link(t,slot,parent&65535);
    kern_tree_mark(t,n);
    t->count++;
    return kern_tree_id(t,n);
}
/* Removes the node and everything below it. */
static inline int kern_tree_remove(KernTree *t,KernNodeId id)
{
    if (!kern_tree_get(t,id)) return -13;
    unsigned root=id&65535,slot=root;
    kern_tree_unlink(t,root);
    for (;;) {
        /* Leaves first, so the parent link is still there to climb back. */
        while (t->nodes[slot-1].first) slot=t->nodes[slot-1].first;
        KernNode *n=&t->nodes[slot-1];
        unsigned next=n->next,parent=n->parent;
        if (n->known_debug) (void)kern_debug_node(kern_tree_id(t,n),0,"",0);
        n->live=0;
        t->count--;
        if (n->generation==65535) n->next=0;     /* retire rather than wrap */
        else {n->generation++;n->next=t->free;t->free=(uint16_t)slot;}
        if (slot==root) return 0;
        t->nodes[parent-1].first=(uint16_t)next;
        slot=parent;
    }
}
/* Keeps the local transform. The node moves in front of siblings of equal z. */
static inline int kern_tree_reparent(KernTree *t,KernNodeId id,KernNodeId parent)
{
    KernNode *n=kern_tree_get(t,id);
    if (!n || (parent && !kern_tree_get(t,parent))) return -13;
    for (unsigned p=parent&65535;p;p=t->nodes[p-1].parent) if (p==(id&65535)) return -40;
    kern_tree_unlink(t,id&65535);
    kern_tree_link(t,id&65535,parent&65535);
    kern_tree_mark(t,n);
    return 0;
}
/* Orders siblings; children always paint over their parent. */
static inline int kern_tree_order(KernTree *t,KernNodeId id,int16_t z)
{
    KernNode *n=kern_tree_get(t,id);
    if (!n) return -13;
    if (n->z==z) return 0;
    kern_tree_unlink(t,id&65535);
    n->z=z;
    kern_tree_link(t,id&65535,n->parent);
    return 0;
}
static inline int kern_tree_rename(KernTree *t,KernNodeId id,const char *name)
{
    KernNode *n=kern_tree_get(t,id);
    if (!n) return -13;
    if (n->name!=name) {n->name=name;kern_tree_mark(t,n);}
    return 0;
}
static inline KernNodeId kern_tree_parent(const KernTree *t,KernNodeId id)
{
    const KernNode *n=kern_tree_get(t,id);
    return n && n->parent?kern_tree_id(t,&t->nodes[n->parent-1]):0;
}
/* First node with this name below `from` (0 = the whole tree), paint order. */
static inline KernNodeId kern_tree_find(const KernTree *t,KernNodeId from,const char *name)
{
    if (from && !kern_tree_get(t,from)) return 0;
    unsigned stop=from?kern_tree_next(t,from&65535,1):0;
    unsigned slot=from?t->nodes[(from&65535)-1].first:t->first;
    for (;slot && slot!=stop;slot=kern_tree_next(t,slot,0)) {
        const char *a=t->nodes[slot-1].name,*b=name;
        if (!a) continue;
        while (*a && *a==*b) {a++;b++;}
        if (*a==*b) return kern_tree_id(t,&t->nodes[slot-1]);
    }
    return 0;
}

static inline int kern_tree_clear(KernTree *t,KernNodeId id)
{
    KernNode *n=kern_tree_get(t,id);
    if (!n) return -13;
    n->content=KERN_NODE_EMPTY;
    return 0;
}
static inline int kern_tree_round(KernTree *t,KernNodeId id,KernBox box,unsigned radius,uint32_t color)
{
    KernNode *n=kern_tree_get(t,id);
    if (!n) return -13;
    n->content=KERN_NODE_FILL;n->box=box;n->color=color;
    n->radius=(uint16_t)(radius>65535?65535:radius);
    return 0;
}
static inline int kern_tree_fill(KernTree *t,KernNodeId id,KernBox box,uint32_t color)
{
    return kern_tree_round(t,id,box,0,color);
}
static inline int kern_tree_image(KernTree *t,KernNodeId id,int texture,KernBox box,KernBox src,uint32_t tint)
{
    KernNode *n=kern_tree_get(t,id);
    if (!n) return -13;
    n->content=KERN_NODE_IMAGE;n->texture=texture;n->box=box;n->src=src;n->color=tint;
    return 0;
}
/* The string is read at every draw, so a buffer may change in place. */
static inline int kern_tree_text(KernTree *t,KernNodeId id,KernBox box,unsigned size,int align,
                                 uint32_t color,const char *text)
{
    KernNode *n=kern_tree_get(t,id);
    if (!n) return -13;
    n->content=KERN_NODE_TEXT;n->box=box;n->size=(uint16_t)size;n->align=(uint8_t)align;
    n->color=color;n->text=text;
    return 0;
}

/* sin of angle/65536 turns, 16.16. Exact at quarter turns. */
static inline int32_t kern_sin(uint16_t angle)
{
    static const uint16_t quarter[33]={0,3216,6424,9616,12785,15924,19024,22078,25080,28020,30893,
        33692,36410,39040,41576,44011,46341,48559,50660,52639,54491,56212,57798,59244,60547,61705,
        62714,63572,64277,64827,65220,65457,65535};
    unsigned a=angle&16383;
    if (angle&16384) a=16384-a;
    int32_t v=65536;
    if (a<16384) {
        unsigned i=a>>9,f=a&511,next=i==31?65536:quarter[i+1];
        v=(int32_t)(quarter[i]+((next-quarter[i])*f+256)/512);
    }
    return angle&32768?-v:v;
}
static inline int32_t kern_clamp(int64_t v)
{
    return v>INT32_MAX?INT32_MAX:v<INT32_MIN?INT32_MIN:(int32_t)v;
}
static inline int32_t kern_fixed(int64_t v) {return kern_clamp((v+32768)>>16);}
/* Refreshes world transform and alpha; the parent must be current. */
static inline void kern_tree_resolve(KernTree *t,KernNode *n)
{
    static const int32_t identity[6]={KERN_ONE,0,0,KERN_ONE,0,0};
    const KernNode *up=n->parent?&t->nodes[n->parent-1]:0;
    const int32_t *p=up?up->world:identity;
    int32_t l[4]={n->scale_x,0,0,n->scale_y};
    if (n->angle) {
        int32_t s=kern_sin(n->angle),c=kern_sin((uint16_t)(n->angle+16384u));
        l[0]=kern_fixed((int64_t)c*n->scale_x);l[1]=kern_fixed((int64_t)s*n->scale_x);
        l[2]=kern_fixed(-(int64_t)s*n->scale_y);l[3]=kern_fixed((int64_t)c*n->scale_y);
    }
    int32_t *w=n->world;
    w[0]=kern_fixed((int64_t)p[0]*l[0]+(int64_t)p[2]*l[1]);
    w[1]=kern_fixed((int64_t)p[1]*l[0]+(int64_t)p[3]*l[1]);
    w[2]=kern_fixed((int64_t)p[0]*l[2]+(int64_t)p[2]*l[3]);
    w[3]=kern_fixed((int64_t)p[1]*l[2]+(int64_t)p[3]*l[3]);
    int32_t at[2];
    at[0]=kern_clamp(((int64_t)n->x+n->pivot_x)*KERN_ONE-(int64_t)l[0]*n->pivot_x-(int64_t)l[2]*n->pivot_y);
    at[1]=kern_clamp(((int64_t)n->y+n->pivot_y)*KERN_ONE-(int64_t)l[1]*n->pivot_x-(int64_t)l[3]*n->pivot_y);
    for (int i=0;i<2;i++)
        w[i+4]=kern_clamp((int64_t)kern_fixed((int64_t)p[i]*at[0])+kern_fixed((int64_t)p[i+2]*at[1])+p[i+4]);
    unsigned alpha=up?up->world_alpha:255;
    n->world_alpha=(uint8_t)((alpha*n->alpha+127)/255);
}
/* Local pixels to view pixels, 16.16, as in KernCmdTransform. */
static inline int kern_tree_world(KernTree *t,KernNodeId id,int32_t out[6])
{
    if (!kern_tree_get(t,id)) return -13;
    /* Depth is unbounded, so resolve top-down without recursion. */
    unsigned slot=id&65535,done=0;
    while (done!=slot) {
        unsigned at=slot;
        while (t->nodes[at-1].parent!=done) at=t->nodes[at-1].parent;
        kern_tree_resolve(t,&t->nodes[at-1]);
        done=at;
    }
    for (int i=0;i<6;i++) out[i]=t->nodes[slot-1].world[i];
    return 0;
}
static inline int kern_tree_shown(const KernTree *t,KernNodeId id)
{
    if (!kern_tree_get(t,id)) return 0;
    for (unsigned at=id&65535;at;at=t->nodes[at-1].parent) if (!t->nodes[at-1].visible) return 0;
    return 1;
}
static inline int kern_tree_flat(const int32_t *w)
{
    return w[0]==KERN_ONE && !w[1] && !w[2] && w[3]==KERN_ONE && !((w[4]|w[5])&65535);
}
static inline int kern_tree_inside(const KernNode *n,int x,int y)
{
    const int32_t *w=n->world;
    int64_t lx,ly;
    if (kern_tree_flat(w)) {
        lx=x-w[4]/65536;ly=y-w[5]/65536;
    } else {
        /* Invert at the pixel centre. 16.16 products, 48.16 determinant. */
        int64_t det=((int64_t)w[0]*w[3]-(int64_t)w[1]*w[2])>>16;
        if (!det) return 0;
        int64_t dx=(int64_t)x*KERN_ONE+32768-w[4],dy=(int64_t)y*KERN_ONE+32768-w[5];
        lx=((w[3]*dx-w[2]*dy)/det)>>16;
        ly=((w[0]*dy-w[1]*dx)/det)>>16;
    }
    return lx>=n->box.x && ly>=n->box.y && lx<n->box.x+n->box.w && ly<n->box.y+n->box.h;
}
/* The topmost shown node with touch set whose box contains the view pixel. */
static inline KernNodeId kern_tree_hit(KernTree *t,int x,int y)
{
    unsigned hit=0;
    for (unsigned slot=t->first;slot;) {
        KernNode *n=&t->nodes[slot-1];
        if (n->visible) {
            kern_tree_resolve(t,n);
            if (n->touch && kern_tree_inside(n,x,y)) hit=slot;
        }
        slot=kern_tree_next(t,slot,!n->visible);
    }
    return hit?kern_tree_id(t,&t->nodes[hit-1]):0;
}
/* Tells the debug kernel about new, moved or renamed nodes. Costs one test
   when nothing changed. kern_tree_draw calls it. */
static inline void kern_tree_report(KernTree *t)
{
    if (!t->debug_pending) return;
    t->debug_pending=0;
    for (unsigned slot=t->first;slot;slot=kern_tree_next(t,slot,0)) {
        KernNode *n=&t->nodes[slot-1];
        if (!n->stale_debug) continue;
        const char *name=n->name && n->name[0]?n->name:"node";
        unsigned bytes=0;
        while (name[bytes]) bytes++;
        KernNodeId id=kern_tree_id(t,n);
        (void)kern_debug_node(id,kern_tree_parent(t,id),name,bytes);
        n->stale_debug=0;n->known_debug=1;
    }
}
/* Appends every shown node in paint order. `base` supplies layer, clip and an
   outer alpha; its transform and node are ignored. */
static inline int kern_tree_draw(KernTree *t,KernList *l,const KernPaint *base)
{
    kern_tree_report(t);
    KernPaint paint=base?*base:KERN_PAINT;
    unsigned outer=paint.alpha;
    for (unsigned slot=t->first;slot;) {
        KernNode *n=&t->nodes[slot-1];
        int skip=!n->visible || !n->alpha;
        if (!skip) {
            kern_tree_resolve(t,n);
            paint.alpha=(uint8_t)((n->world_alpha*outer+127)/255);
            KernBox box=n->box;
            int draws=n->content && paint.alpha && box.w && box.h;
            if (draws) {
                const int32_t *w=n->world;
                paint.node=kern_tree_id(t,n);
                paint.transform=0;
                if (kern_tree_flat(w)) {
                    int x=box.x+w[4]/65536,y=box.y+w[5]/65536;
                    draws=x>=-32768 && x<=32767 && y>=-32768 && y<=32767;
                    box.x=(int16_t)x;box.y=(int16_t)y;
                } else paint.transform=kern_list_transform(l,w);
            }
            if (draws) {
                if (n->content==KERN_NODE_FILL) kern_list_round(l,&paint,box,n->radius,n->color);
                else if (n->content==KERN_NODE_IMAGE)
                    kern_list_image(l,&paint,n->texture,box,n->src,n->color);
                else if (n->text) kern_list_text(l,&paint,box,n->size,n->align,n->color,n->text);
            }
        }
        slot=kern_tree_next(t,slot,skip);
    }
    return l->error;
}
