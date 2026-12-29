#pragma once
#include <stdint.h>
/* Kern guest ABI 2. All values are wasm32; no native pointer crosses it.
   Import module "kern". Every import returns a negative errno on failure.

   The interface is flat. Hierarchy lives in the guest: a draw names its layer,
   transform and node by id, so submission order is paint order and nothing
   has to be opened and closed. */
enum { KERN_ABI2=2 };

typedef struct { int16_t x,y; uint16_t w,h; } KernBox;

/* ---- Frame: one buffer of records per kern_submit ----------------------
   Each record starts with {op, bytes}; bytes includes the header and is a
   multiple of 4. The whole buffer is validated before anything is painted;
   on error the previous frame stays visible. Coordinates are view pixels.
   Views are painted by the UI: inside kern_invoke, submit and text_width
   return -11. Change state there; every view then gets a kern_frame.
   Submitting from kern_open, kern_frame and kern_pause is fine. */
enum { KERN_CMD_BACKGROUND=1, KERN_CMD_TRANSFORM, KERN_CMD_LAYER,
       KERN_CMD_FILL, KERN_CMD_IMAGE, KERN_CMD_TEXT, KERN_CMD_QUAD, KERN_CMD_SCENE };

typedef struct { uint16_t op,bytes; } KernCmd;

/* Clear color, 0xRRGGBB. At most one, first in the buffer. Default black. */
typedef struct { KernCmd cmd; uint32_t color; } KernCmdBackground;

/* Defines transform `id` (1..65535) for later records. 16.16 fixed point:
   x' = a*x + c*y + tx, y' = b*x + d*y + ty, in view pixels. */
typedef struct { KernCmd cmd; uint16_t id,reserved; int32_t a,b,c,d,tx,ty; } KernCmdTransform;

/* Declares offscreen layer `id` (1..65535). Later draws that name it render
   into it; it is composited into `parent` (0 = the view, or a layer declared
   earlier) at this record's place in the paint order. */
typedef struct {
    KernCmd cmd;
    uint16_t id,parent;
    KernBox bounds;
    uint8_t alpha,reserved[3];
    uint32_t node;
} KernCmdLayer;

/* Common to every draw. `clip` is in view pixels, applied after the
   transform; a 0x0 clip means the whole view. `node` is only read by
   the debug kernel; 0 = none. */
typedef struct {
    KernCmd cmd;
    uint16_t layer,transform;
    KernBox clip;
    uint32_t node;
    uint32_t color;          /* 0xRRGGBB: fill, text, and A8 image tint */
    uint8_t alpha,reserved[3];
} KernDrawHead;

/* Corners are antialiased; radius is limited to half the shorter side. */
typedef struct { KernDrawHead head; KernBox dst; uint16_t radius,reserved; } KernCmdFill;
/* src is scaled to dst when the sizes differ (nearest neighbour). */
typedef struct { KernDrawHead head; KernBox dst,src; int32_t texture; } KernCmdImage;
/* UTF-8 follows the struct, zero-padded to 4 bytes. The box wraps nothing:
   one line, aligned inside dst horizontally, vertically centred. */
typedef struct {
    KernDrawHead head;
    KernBox dst;
    uint16_t size,length;    /* pixel size, UTF-8 bytes */
    uint8_t align,reserved[3];
} KernCmdText;
enum { KERN_ALIGN_LEFT, KERN_ALIGN_CENTER, KERN_ALIGN_RIGHT };
/* src drawn with perspective onto four corners, 16.16 view pixels: those of
   the picture's top left, top right, bottom left and bottom right. The shape
   must be convex or nothing is drawn. head.transform must be 0. Each
   coordinate is within +-16383 pixels. For floors, walls and turning cards. */
typedef struct { KernDrawHead head; KernBox src; int32_t texture,x[4],y[4]; } KernCmdQuad;

/* ---- 3D --------------------------------------------------------------------
   A scene is one record: a camera, a light and `count` KernMeshDraw behind it.
   It is rendered at width x height with a depth buffer, then scaled to dst
   like an image, so half the view's size costs a quarter. It is rendered
   again only when something other than dst, clip, transform or alpha changes.
   At most KERN_MAX_SCENES in a frame.

   With KERN_SCENE_SMOOTH a picture of half the size on screen is enlarged by
   blending neighbours (without a transform; other sizes may land a fraction of
   a pixel off). The GPU lets its outermost pixels fade: where that would show,
   render one pixel more on each side and let dst reach two beyond the view.

   Camera space: x right, y up, z away from the viewer. A point lands at
   x*focal_x/z, -y*focal_y/z from the middle of the picture, in its pixels.
   Whatever hierarchy, animation or camera a program has, it multiplies down to
   one matrix per mesh.

   Fog blends colors towards `fog`, from none at z = fog_start to all of it at
   fog_end. It is worked out at the vertices and runs straight between them, so
   a triangle much longer than the fog is deep needs splitting; on a texture it
   is exact. Meshes behind fog_end are still drawn, in the color of the fog:
   nothing pops up, whatever is behind them. Where that is the same color, a
   program can leave them out and nobody will see it. */
enum { KERN_MAX_SCENES=4, KERN_MAX_SCENE_SIDE=1024, KERN_MAX_MESH_VERTICES=16384 };
enum { KERN_SCENE_TRANSPARENT=1,             /* where no mesh is, what is below shows */
       KERN_SCENE_FOG=2,                     /* without it the fog's fields are ignored */
       KERN_SCENE_SMOOTH=4 };                /* enlarged softly instead of in blocks */
enum { KERN_MESH_TWO_SIDED=1 };
typedef struct {
    KernDrawHead head;       /* color: the background at the bottom */
    KernBox dst;
    uint16_t width,height,count,flags;
    uint32_t top;            /* the background at the top, blended down to color */
    float focal_x,focal_y,near;
    float light[3];          /* camera space, towards the light, length 1 */
    float ambient;           /* 0..1: brightness facing away from it */
    uint32_t fog;            /* 0xRRGGBB; not the background's, which stays as it is */
    float fog_start,fog_end; /* 0 <= start < end <= 1e6 */
} KernCmdScene;
typedef struct {
    int32_t mesh,texture;    /* texture 0 = none; RGB565 only */
    uint32_t color,flags;    /* color multiplies the mesh's own */
    float m[12];             /* rows of 3x4: camera = m * (x,y,z,1) */
} KernMeshDraw;
/* uv: 4096 is the whole texture. Sides that are powers of two repeat, others
   clamp. A normal of 0,0,0 is not lit. */
typedef struct { int16_t x,y,z; uint16_t color; int16_t u,v; int8_t normal[3],reserved; } KernVertex;

/* ---- Textures ------------------------------------------------------------
   Rows are tightly packed, little endian. The host keeps its own copy.
   RGB565A8 appends a full alpha plane. INDEX8 is preceded by 256 ARGB8888
   palette entries. Textures belong to the instance and work in all views.
   Destroying one that is on screen is allowed: painted frames keep their
   pixels, but later frames must not name it. */
enum { KERN_TEX_RGB565=1, KERN_TEX_RGB565A8, KERN_TEX_ARGB8888, KERN_TEX_A8, KERN_TEX_INDEX8 };

/* ---- Events ---------------------------------------------------------------
   Queued by the host, drained by the guest, normally in kern_frame. */
enum { KERN_EV_DOWN=1, KERN_EV_MOVE, KERN_EV_UP, KERN_EV_CANCEL, KERN_EV_ACCEL,
       KERN_EV_LOST };       /* a = events dropped since the last drain */
typedef struct {
    uint32_t at;             /* ms, same clock as kern_now */
    uint16_t type,view;
    int32_t a,b,c;           /* touch: x, y, finger. accel: x, y, z in mm/s^2 */
} KernEvent;

/* ---- View control ---------------------------------------------------------- */
enum { KERN_VIEW_INTERVAL=1, /* ms between kern_frame calls, default 33; 0 = only on events */
       KERN_VIEW_AWAKE,      /* 1, the default: the screen stays on while the view shows. 0 = it may go dark */
       KERN_VIEW_ACCEL,      /* sample period in ms; 0 = off */
       KERN_VIEW_CLOSE,      /* end this view and tell the page; value unused */
       KERN_VIEW_FINGERS,    /* 2 = the second finger too, as finger 1; default 1. Returns
                                how many the panel has reported at once so far: 0 or 1
                                says nothing yet, since nobody may have tried */
       KERN_VIEW_FACT };     /* returns the touch controller's address; value 0 */
typedef struct { uint16_t width,height; KernBox usable; } KernViewInfo;

#ifdef __wasm__
#define KERN_IMPORT2(name) __attribute__((import_module("kern"), import_name(name)))
#define KERN_EXPORT2(name) __attribute__((export_name(name)))
#else
#define KERN_IMPORT2(name)
#define KERN_EXPORT2(name)
#endif

KERN_IMPORT2("submit") int kern_submit(int view,const void *commands,unsigned bytes);
KERN_IMPORT2("texture_create") int kern_texture_create(int format,unsigned w,unsigned h,const void *data,unsigned bytes);
KERN_IMPORT2("texture_update") int kern_texture_update(int texture,int x,int y,unsigned w,unsigned h,const void *data,unsigned bytes);
KERN_IMPORT2("texture_destroy") int kern_texture_destroy(int texture);
/* count 16-bit indices, three to a triangle, counter-clockwise when seen from
   the front. The host keeps its own copy. */
KERN_IMPORT2("mesh_create") int kern_mesh_create(const KernVertex *vertices,unsigned vertex_count,const uint16_t *indices,unsigned count);
KERN_IMPORT2("mesh_destroy") int kern_mesh_destroy(int mesh);
/* Waits until everything submitted has been drawn. For measuring only. */
KERN_IMPORT2("sync") int kern_sync(void);
/* Returns the advance width in pixels, or an error. */
KERN_IMPORT2("text_width") int kern_text_width(unsigned size,const char *utf8,unsigned bytes);
KERN_IMPORT2("events") int kern_events(KernEvent *out,unsigned capacity);
KERN_IMPORT2("view_info") int kern_view_info(int view,KernViewInfo *out);
KERN_IMPORT2("view_set") int kern_view_set(int view,int option,int value);
KERN_IMPORT2("now") uint32_t kern_now(void);
/* Delivered to program.on(name, fn) in the QuickApp. Bytes are copied. */
KERN_IMPORT2("emit") int kern_emit(const char *name,unsigned name_bytes,const void *data,unsigned bytes);
/* Only inside kern_invoke: the bytes program.invoke() returns. */
KERN_IMPORT2("reply") int kern_reply(const void *data,unsigned bytes);
/* Debug kernel: mirrors the guest's tree. A release kernel returns 0 and
   does nothing. parent 0 = root. An empty name removes the node.
   id 0: `name` is a line for `kern log`, at most 160 bytes. See kern_log. */
KERN_IMPORT2("debug_node") int kern_debug_node(uint32_t id,uint32_t parent,const char *name,unsigned bytes);

/* Audio and compute keep their imports "audio", "buffer" and, only to cancel
   a compute job, "view". See kern.h. */

/* ---- Guest exports ----------------------------------------------------------
   int  kern_abi(void);                          must return KERN_ABI2
   int  kern_open(int view,int w,int h);         negative refuses the view
   void kern_close(int view);
   void kern_pause(int view,int paused);
   void kern_frame(int view,int dt_ms);
   Optional:
   void *kern_alloc(unsigned bytes);             required to receive invoke
   int  kern_invoke(const char *name,unsigned name_bytes,const void *data,unsigned bytes);
   int  kern_debug_set(uint32_t node,int key,int value); */
#ifndef __cplusplus
_Static_assert(sizeof(KernBox)==8 && sizeof(KernCmdBackground)==8 && sizeof(KernCmdTransform)==32 &&
               sizeof(KernCmdLayer)==24 && sizeof(KernDrawHead)==28 && sizeof(KernCmdFill)==40 &&
               sizeof(KernCmdImage)==48 && sizeof(KernCmdText)==44 && sizeof(KernCmdQuad)==72 &&
               sizeof(KernCmdScene)==88 && sizeof(KernMeshDraw)==64 && sizeof(KernVertex)==16 && sizeof(KernEvent)==20 &&
               sizeof(KernViewInfo)==12,"Kern ABI 2 wire layout");
#endif
