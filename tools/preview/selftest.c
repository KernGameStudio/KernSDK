/* Smallest guest that touches every ABI 2 import. Run by selftest.mjs. */
#include "kern_abi2.h"
KERN_IMPORT2("audio") int kern_sound(int op,int a,int b,int c,int d,int e);
KERN_IMPORT2("buffer") int kern_buffer(int op,int arg,void *bytes,unsigned length);
static struct {
    KernCmdBackground background;
    KernCmdTransform spin;
    KernCmdLayer layer;
    KernCmdFill button;
    KernCmdImage tile;
    KernCmdText label;
    char text[8];
} frame;
static uint32_t pool[256];
static unsigned used;
static int width,height,tile,taps,errors;
KERN_EXPORT2("kern_abi") int kern_abi(void) {return KERN_ABI2;}
KERN_EXPORT2("kern_open") int kern_open(int view,int w,int h)
{
    static uint16_t pixels[64];
    KernViewInfo info;
    width=w;height=h;
    if (kern_view_info(view,&info)<0 || info.width!=w || info.usable.h!=h) return -22;
    for (int i=0;i<64;i++) pixels[i]=(i+i/8)&1?0xffe0:0x001f;
    tile=kern_texture_create(KERN_TEX_RGB565,8,8,pixels,sizeof(pixels));
    int spare=kern_texture_create(KERN_TEX_RGB565,8,8,pixels,sizeof(pixels));
    if (kern_texture_destroy(spare) || kern_texture_destroy(spare)!=-13) return -71;
    kern_debug_node(1,0,"panel",5);
    kern_debug_node(2,1,"button",6);
    if (kern_view_set(view,KERN_VIEW_INTERVAL,20) || kern_view_set(view,KERN_VIEW_ACCEL,20)) return -71;
    return tile<0?tile:0;
}
KERN_EXPORT2("kern_close") void kern_close(int view) {(void)view;kern_texture_destroy(tile);}
KERN_EXPORT2("kern_pause") void kern_pause(int view,int on) {(void)view;(void)on;}
KERN_EXPORT2("kern_alloc") void *kern_alloc(unsigned n)
{
    n=(n+3)/4;
    if (used+n>256) used=0;
    void *p=pool+used;
    used+=n;
    return n<=256?p:0;
}
KERN_EXPORT2("kern_invoke") int kern_invoke(const char *name,unsigned nn,const void *p,unsigned n)
{
    if (nn!=4 || name[0]!='e') return -2;
    return kern_reply(p,n);
}
KERN_EXPORT2("kern_frame") void kern_frame(int view,int dt)
{
    KernEvent e[4];
    int n;
    while ((n=kern_events(e,4))>0) for (int i=0;i<n;i++) {
        if (e[i].type==KERN_EV_DOWN && e[i].b>=height-60) {
            taps++;
            uint16_t red=0xf800;
            kern_texture_update(tile,taps%8,0,1,1,&red,2);
            kern_emit("tap",3,&taps,4);
        }
        if (e[i].type==KERN_EV_ACCEL && e[i].c==9807) kern_emit("accel",5,0,0);
    }
    if (dt<0 || kern_sound(1,0,0,0,0,0) || kern_buffer(1,0,pool,4) || kern_text_width(24,"Kern",4)<20) errors++;
    int cx=width/2,t=(int)(kern_now()/20%64);
    int c=65536-t*512,s=t*1024;
    frame.background=(KernCmdBackground){{KERN_CMD_BACKGROUND,8},0x102040};
    frame.spin=(KernCmdTransform){{KERN_CMD_TRANSFORM,32},1,0,c,s,-s,c,cx<<16,(height/2)<<16};
    frame.layer=(KernCmdLayer){{KERN_CMD_LAYER,24},1,0,{0,height-60,width,60},(taps&1)?128:255,{0},1};
    frame.button=(KernCmdFill){{{KERN_CMD_FILL,40},1,0,{0,0,0,0},2,0x20a060,255,{0}},{20,height-54,width-40,44},22,0};
    frame.tile=(KernCmdImage){{{KERN_CMD_IMAGE,48},0,1,{0,0,0,0},0,0,255,{0}},{-48,-48,96,96},{0,0,8,8},tile};
    frame.label=(KernCmdText){{{KERN_CMD_TEXT,52},1,0,{0,0,0,0},2,0xffffff,255,{0}},{20,height-54,width-40,44},24,8,KERN_ALIGN_CENTER,{0}};
    const char *label=errors?"ERROR   ":"Kern \xe6\x98\x9f";
    for (int i=0;i<8;i++) frame.text[i]=label[i];
    kern_submit(view,&frame,sizeof(frame));
}
