/* global AudioWorkletProcessor, registerProcessor */
class VoiceCapture extends AudioWorkletProcessor {
  process(inputs) {
    const channel = inputs[0]?.[0];
    if (!channel?.length) return true;
    const samples = new Int16Array(channel.length);
    let energy = 0;
    for (let i = 0; i < channel.length; i++) {
      const value = Math.max(-1, Math.min(1, channel[i]));
      samples[i] = value * (value < 0 ? 32768 : 32767);
      energy += value * value;
    }
    this.port.postMessage({ samples, level: Math.sqrt(energy / channel.length) }, [samples.buffer]);
    return true;
  }
}

registerProcessor("voice-capture", VoiceCapture);
