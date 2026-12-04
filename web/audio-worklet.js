// WebAudio AudioWorkletProcessor that plays mono f32 PC-speaker PCM chunks
// produced by Rust's `PcSpeakerSynth` (exact ZZT.EXE 3.2 frequency/drum tables,
// 18.2065 Hz PIT sequencer, and 4.5 kHz RC low-pass filter; ADR 0071).

const RING_CAPACITY = 16384; // ~340 ms at 48 kHz

class ZztPcSpeakerProcessor extends AudioWorkletProcessor {
  constructor() {
    super();
    this.ring = new Float32Array(RING_CAPACITY);
    this.readIdx = 0;
    this.writeIdx = 0;
    this.buffered = 0;
    this.gen = 0;
    this.receivedSamples = 0;
    this.reportCounter = 0;

    this.port.onmessage = (event) => {
      const msg = event.data;
      if (!msg) return;
      if (msg.type === "clear") {
        this.gen = typeof msg.gen === "number" ? msg.gen : this.gen + 1;
        this.readIdx = 0;
        this.writeIdx = 0;
        this.buffered = 0;
        this.receivedSamples = 0;
        this.port.postMessage({
          type: "level",
          buffered: 0,
          receivedSamples: 0,
          gen: this.gen,
        });
        return;
      }
      if (msg.type === "pcm" && msg.samples instanceof Float32Array) {
        if (typeof msg.gen === "number" && msg.gen !== this.gen) {
          return;
        }
        this.receivedSamples += msg.samples.length;
        this.pushSamples(msg.samples);
      }
    };
  }

  pushSamples(samples) {
    const len = samples.length;
    for (let i = 0; i < len; i++) {
      if (this.buffered >= RING_CAPACITY) {
        // Drop oldest sample on extreme backpressure rather than growing latency.
        this.readIdx = (this.readIdx + 1) & (RING_CAPACITY - 1);
        this.buffered--;
      }
      this.ring[this.writeIdx] = samples[i];
      this.writeIdx = (this.writeIdx + 1) & (RING_CAPACITY - 1);
      this.buffered++;
    }
  }

  process(_inputs, outputs) {
    const output = outputs[0];
    if (!output || output.length === 0) {
      return true;
    }

    const ch0 = output[0];
    const frames = ch0.length;

    for (let i = 0; i < frames; i++) {
      if (this.buffered > 0) {
        ch0[i] = this.ring[this.readIdx];
        this.readIdx = (this.readIdx + 1) & (RING_CAPACITY - 1);
        this.buffered--;
      } else {
        ch0[i] = 0.0;
      }
    }

    // Duplicate mono PC-speaker output to remaining channels.
    for (let ch = 1; ch < output.length; ch++) {
      output[ch].set(ch0);
    }

    // Report queue occupancy with monotonic receivedSamples + generation so
    // the main thread computes exact in-flight occupancy without races.
    this.reportCounter++;
    if ((this.reportCounter & 3) === 0) {
      this.port.postMessage({
        type: "level",
        buffered: this.buffered,
        receivedSamples: this.receivedSamples,
        gen: this.gen,
      });
    }

    return true;
  }
}

registerProcessor("zzt-pc-speaker", ZztPcSpeakerProcessor);
