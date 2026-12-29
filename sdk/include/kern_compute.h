#pragma once
#include "kern.h"

/* Submit 1..32 positive-size rectangles. A positive ticket is scoped to
   the calling instance. Finish once with the same count or cancel. */
static inline int kern_overlap_submit(const KernRect *boxes,unsigned count,int preference)
{
    if (!boxes || !count || count>KERN_MAX_BOXES) return -22;
    return kern_buffer(KERN_OVERLAP_SUBMIT,preference,(void *)boxes,count*sizeof(*boxes));
}
/* 1 = CP result, 0 = local result, negative = error. */
static inline int kern_overlap_finish(int ticket,uint32_t *masks,unsigned count)
{
    if (!masks || !count || count>KERN_MAX_BOXES) return -22;
    return kern_buffer(KERN_OVERLAP_FINISH,ticket,masks,count*sizeof(*masks));
}
static inline int kern_compute_cancel(int ticket) {return kern_view(KERN_COMPUTE_CANCEL,ticket);}
