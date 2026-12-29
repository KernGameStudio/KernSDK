#pragma once
#include "kern_abi2.h"
/* Kern guest API. Graphics, input and views: kern_abi2.h. This file adds the
   audio and compute imports. */
enum { KERN_OPEN=1, KERN_PROGRAM, KERN_NOTE, KERN_PLAY, KERN_STOP, KERN_PAUSE, KERN_RESUME,
       KERN_SAMPLES, KERN_UNDERRUNS, KERN_STATUS, KERN_EVENT, KERN_HEADPHONES,
       KERN_LAYER, KERN_EFFECT };
enum { KERN_CLIP=1, KERN_SNAPSHOT=2, KERN_SMF=6, KERN_OVERLAP_SUBMIT=12, KERN_OVERLAP_FINISH=13,
       KERN_BANK=14, KERN_SONG=15, KERN_OPUS=16 };
enum { KERN_BANK_SOUND=7 };      /* KERN_EVENT and KERN_EFFECT: instrument 0 of the bank */
enum { KERN_COMPUTE_CANCEL=11, KERN_MAX_BOXES=32, KERN_COMPUTE_AUTO=0, KERN_COMPUTE_AP=1 };
enum { KERN_BT_PAUSE=2, KERN_BT_RESUME=3, KERN_BT_TICK=5, KERN_BT_STATE=6,
       KERN_BT_SENT=7, KERN_BT_CONTROL=8, KERN_BT_UNDERRUNS=9, KERN_BT_PACKETS=10,
       KERN_BT_RETRIES=12, KERN_BT_LOCAL_STATE=13, KERN_BT_MAX_GAP=14, KERN_BT_CP=15 };
typedef KernBox KernRect;
/* kern_buffer(KERN_OPUS,预备毫秒,路径,路径字节数) 开始连续播放。
   支持包内相对路径或当前快应用的 internal://files/ 路径，私有录音须以 .opus 结尾。
   Ogg Opus 单声道 12 kHz，CELT 20 ms，24 kb/s CBR。引擎异步读取、解码与补音。
   KERN_STATUS / KERN_BT_STATE 返回播放错误。暂停和停止与音序共用接口。 */
/* Sampled instruments and looping songs. Sound goes to Bluetooth headsets only;
   without one these calls return a negative error and nothing else happens.

   kern_buffer(KERN_BANK,0,bytes,n)        copies a bank, at most 64 KiB, and keeps
                                           it until the program ends. The memory is
                                           the program's again afterwards.
   kern_buffer(KERN_SONG,fade_ms,bytes,n)  opens the sound if needed and plays. What
                                           plays fades out first. The stream stays
                                           open until KERN_STOP.
   kern_sound(KERN_LAYER,level,ms,0,0,0)   the song's second layer, 0..255, silent
                                           when the sound opens
   kern_sound(KERN_EFFECT,sound,key,gain,ms,0)   one sound over the music, at most 8
                                           waiting. Heard after the audio already
                                           buffered, about 0.2 s plus the headset.

   Bank, little-endian: "NSB1", u8 instruments (1..16), u8 samples (1..32), u16 0;
     instrument, 12 bytes: u8 sample, u8 sample from key `split` up, u8 split, u8 gain,
       u16 attack ms, u16 decay ms, u16 release ms (the last two are time
       constants), u8 sustain (255 = the peak), u8 0;
     sample, 16 bytes: u32 period of the root pitch in samples (16.16; 11025 of them
       a second are heard, and a note goes two octaves up at most), u32 offset
       into the data, u16 samples, u16 loop start (the length = no loop), i16
       decoder value and u8 decoder index at the loop start, u8 index at the start;
     data: 4-bit IMA ADPCM, low nibble first, every sample from value 0.
   Song: u16 microseconds a tick, u16 notes, u16 loop start, u16 loop end (ticks; 0
     plays once), then five bytes a note: ticks since the note before, length in
     ticks, key 24..96, gain 1..100, instrument + 16 for the second layer. */
KERN_IMPORT2("audio") int kern_sound(int op,int a,int b,int c,int d,int e);
KERN_IMPORT2("buffer") int kern_buffer(int op,int arg,void *bytes,unsigned length);
KERN_IMPORT2("view") int kern_view(int op,int arg);
/* A line for `kern log`. Release kernels keep quiet. */
static inline void kern_log(const char *line)
{
    unsigned n=0;
    while (line[n]) n++;
    if (n) (void)kern_debug_node(0,0,line,n);
}
