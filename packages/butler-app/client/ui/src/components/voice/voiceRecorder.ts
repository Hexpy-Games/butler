import { VOICE_LEVELS_PER_SECOND } from "@/butler-ds";

const SAMPLE_RATE = 16_000;
const LEVEL_SAMPLES = SAMPLE_RATE / VOICE_LEVELS_PER_SECOND;
const MAX_SECONDS = 300;
const HEADER_BYTES = 44;

function encodeWav(blocks: Int16Array[], length: number): Uint8Array {
  const wav = new Uint8Array(HEADER_BYTES + length * 2);
  const header = new DataView(wav.buffer);
  wav.set([82, 73, 70, 70], 0); // RIFF
  header.setUint32(4, wav.byteLength - 8, true);
  wav.set([87, 65, 86, 69, 102, 109, 116, 32], 8); // WAVEfmt
  header.setUint32(16, 16, true);
  header.setUint16(20, 1, true);
  header.setUint16(22, 1, true);
  header.setUint32(24, SAMPLE_RATE, true);
  header.setUint32(28, SAMPLE_RATE * 2, true);
  header.setUint16(32, 2, true);
  header.setUint16(34, 16, true);
  wav.set([100, 97, 116, 97], 36); // data
  header.setUint32(40, length * 2, true);
  let offset = HEADER_BYTES;
  for (const block of blocks) {
    for (const sample of block) {
      header.setInt16(offset, sample, true);
      offset += 2;
    }
  }
  return wav;
}

/** 0 at the loudness the agent treats as no speech (-50 dBFS), 1 at -8 dBFS; the curve keeps quiet speech low. */
function meterLevel(rms: number) {
  const decibels = 20 * Math.log10(rms);
  return Math.max(0, Math.min(1, (decibels + 50) / 42)) ** 1.4;
}

export function recordVoice(onLevel: (level: number) => void, onLimit: () => void) {
  let stream: MediaStream | undefined;
  let context: AudioContext | undefined;
  let worklet: AudioWorkletNode | undefined;
  let timeout: number | undefined;
  let closed = false;
  let length = 0;
  let nextLevel = LEVEL_SAMPLES;
  let energy = 0;
  let measured = 0;
  const blocks: Int16Array[] = [];

  function cancel() {
    closed = true;
    window.clearTimeout(timeout);
    window.removeEventListener("unload", cancel);
    stream?.getTracks().forEach(track => track.stop());
    if (worklet) {
      worklet.port.onmessage = null;
      worklet.port.close();
      worklet.disconnect();
    }
    if (context && context.state !== "closed") void context.close();
    stream = context = worklet = undefined;
    blocks.length = 0;
  }

  window.addEventListener("unload", cancel);
  const ready = (async () => {
    try {
      stream = await navigator.mediaDevices.getUserMedia({
        audio: { channelCount: 1, echoCancellation: true, noiseSuppression: true, autoGainControl: true },
      });
      if (closed) { cancel(); return; }
      context = new AudioContext({ sampleRate: SAMPLE_RATE });
      await context.audioWorklet.addModule("/voice-worklet.js");
      if (closed) return;
      worklet = new AudioWorkletNode(context, "voice-capture", { numberOfOutputs: 0 });
      worklet.port.onmessage = ({ data }: MessageEvent<{ samples: Int16Array; level: number }>) => {
        const samples = data.samples.subarray(0, SAMPLE_RATE * MAX_SECONDS - length);
        blocks.push(samples);
        length += samples.length;
        energy += data.level ** 2 * data.samples.length;
        measured += data.samples.length;
        if (length >= nextLevel) {
          nextLevel += LEVEL_SAMPLES;
          onLevel(meterLevel(Math.sqrt(energy / measured)));
          energy = measured = 0;
        }
        if (length >= SAMPLE_RATE * MAX_SECONDS) onLimit();
      };
      context.createMediaStreamSource(stream).connect(worklet);
      await context.resume();
      if (!closed) timeout = window.setTimeout(onLimit, MAX_SECONDS * 1000);
    } catch (error) {
      cancel();
      throw error;
    }
  })();

  return { ready, cancel, stop() {
    try { return encodeWav(blocks, length); }
    finally { cancel(); }
  } };
}
