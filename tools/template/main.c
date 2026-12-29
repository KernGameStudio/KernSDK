/* A dot that follows your finger. Change it into your own app. */
#include "kern_draw.h"

static uint32_t memory[256];
static int view,w,h,x,y,taps;

static int draw(void)
{
    /* One frame is a list of commands. */
    KernList f;
    char text[16];
    int at=sizeof(text)-1,rest=taps;
    text[at]=0;
    do text[--at]=(char)('0'+rest%10); while (rest/=10);
    kern_list_begin(&f,memory,sizeof(memory));
    kern_list_background(&f,0x2b2b2b);
    kern_list_round(&f,0,(KernBox){(int16_t)(x-30),(int16_t)(y-30),60,60},30,0xe3db8a);
    kern_list_text(&f,0,(KernBox){0,(int16_t)(h/8),(uint16_t)w,40},28,KERN_ALIGN_CENTER,0xf4f1df,text+at);
    return kern_list_submit(&f,view);
}
KERN_EXPORT2("kern_abi") int kern_abi(void) {return KERN_ABI2;}
KERN_EXPORT2("kern_open") int kern_open(int id,int width,int height)
{
    view=id;w=width;h=height;x=w/2;y=h/2;taps=0;
    /* Nothing moves by itself: call kern_frame only when something happens. */
    kern_view_set(view,KERN_VIEW_INTERVAL,0);
    return draw();
}
KERN_EXPORT2("kern_close") void kern_close(int id) {(void)id;}
KERN_EXPORT2("kern_pause") void kern_pause(int id,int paused) {(void)id;(void)paused;}
KERN_EXPORT2("kern_frame") void kern_frame(int id,int dt_ms)
{
    KernEvent e;
    (void)id;(void)dt_ms;
    while (kern_events(&e,1)>0) {
        if (e.type==KERN_EV_DOWN || e.type==KERN_EV_MOVE) {x=e.a;y=e.b;}
        else if (e.type==KERN_EV_UP) taps++;
    }
    draw();
}
