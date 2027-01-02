#include "signalsmith-stretch.h"

using Stretch = signalsmith::stretch::SignalsmithStretch<float>;

extern "C" {
void *dj_stretch_new(int channels, int block, int interval) {
    // WebAssembly is built without exceptions; running out of memory ends the page there.
#ifndef __wasm__
    try {
#endif
        auto *s = new Stretch();
        s->configure(channels, block, interval, true);
        return s;
#ifndef __wasm__
    } catch (...) {
        return nullptr;
    }
#endif
}
void dj_stretch_free(void *h) { delete static_cast<Stretch *>(h); }
void dj_stretch_reset(void *h) { static_cast<Stretch *>(h)->reset(); }
int dj_stretch_input_latency(void *h) { return static_cast<Stretch *>(h)->inputLatency(); }
int dj_stretch_output_latency(void *h) { return static_cast<Stretch *>(h)->outputLatency(); }
void dj_stretch_seek(void *h, const float *const *in, int n, double rate) {
    static_cast<Stretch *>(h)->seek(in, n, rate);
}
void dj_stretch_process(void *h, const float *const *in, int nin, float *const *out, int nout) {
    static_cast<Stretch *>(h)->process(in, nin, out, nout);
}
}
