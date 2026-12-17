"""Run the Rust mixer and a synthetic duet through local Edge Opus. No audio devices."""
from array import array
import base64
import json
import math
from pathlib import Path
import subprocess
import wave
from playwright.sync_api import sync_playwright

CHECK = Path(__file__).resolve().parents[1] / "target/release/samehear-check.exe"

ROUND_TRIP = r"""async ({encoded, bitrate, loss}) => {
  const input = new Float32Array(Uint8Array.from(atob(encoded), x => x.charCodeAt(0)).buffer)
  const output = new Float32Array(input.length + 48000)
  let position = 0, packets = 0, discarded = 0, error, pendingGap = 0
  const gaps = []
  const fail = e => { error = e }
  const config = {codec: "opus", sampleRate: 48000, numberOfChannels: 1, bitrate}
  if (!(await AudioEncoder.isConfigSupported(config)).supported) throw Error("No WebCodecs Opus")
  const decoder = new AudioDecoder({error: fail, output: frame => {
    // Edge returns contiguous PCM after an omitted packet. Simulate both
    // that case and a receiver that fills the missing duration with zeros.
    const gap = gaps.shift()
    if (gap == null) throw Error("Unexpected decoded frame")
    if (loss === "silence") position += gap
    frame.copyTo(output.subarray(position), {planeIndex: 0, format: 'f32-planar'})
    position += frame.numberOfFrames
    frame.close()
  }})
  const encoder = new AudioEncoder({error: fail, output: (chunk, meta) => {
    if (meta.decoderConfig) decoder.configure(meta.decoderConfig)
    if (loss && packets >= 111 && packets < 116) {
      discarded++
      pendingGap += Math.round(chunk.duration * 48000 / 1000000)
    } else {
      gaps.push(pendingGap)
      pendingGap = 0
      decoder.decode(chunk)
    }
    packets++
  }})
  encoder.configure(config)
  for (let p = 0; p < input.length; p += 960) {
    const frame = new AudioData({format:'f32', sampleRate:48000, numberOfChannels:1,
       numberOfFrames:960, timestamp:p*1000000/48000, data:input.subarray(p,p+960)})
    encoder.encode(frame)
    frame.close()
  }
  await encoder.flush()
  await decoder.flush()
  if (error) throw error
  if (gaps.length) throw Error("Unmatched encoded packet")
  encoder.close()
  decoder.close()
  const bytes = new Uint8Array(output.buffer, 0, position*4)
  let str = ''
  for (let p = 0; p < bytes.length; p += 8192) str += String.fromCharCode(...bytes.subarray(p,p+8192))
  return {encoded:btoa(str), packets, discarded}
}"""


def check_ducking(page):
    sample = Path(__file__).resolve().parents[1] / "docs/SameHear-Beta5-ducking-20s.wav"
    with wave.open(str(sample), "rb") as f:
        assert (f.getsampwidth(), f.getnchannels(), f.getframerate()) == (2, 1, 48000)
        assert f.getnframes() == 20 * 48000
        source = array("f", (v/32768 for v in array("h", f.readframes(20 * 48000))))

    def envelope(pcm):
        return [math.sqrt(sum(x*x for x in pcm[i:i+480])/480)
                for i in range(0, len(pcm)-479, 480)]

    def similarity(a, b):
        norm = math.sqrt(sum(x*x for x in a)*sum(x*x for x in b))
        return sum(x*y for x, y in zip(a, b)) / norm

    expected = envelope(source)
    for rate in [16000, 32000, 64000]:
        result = page.evaluate(ROUND_TRIP, {
            "encoded": base64.b64encode(source).decode(), "bitrate": rate, "loss": ""
        })
        actual = envelope(array("f", base64.b64decode(result["encoded"])))
        scores = [(similarity(expected, actual[k:k+2000]), k)
                  for k in range(min(10, len(actual) - 1999))]
        score, offset = max(scores)
        actual = actual[offset:offset+2000]
        energy = lambda i: sum(x*x for x in actual[i+895:i+995])
        delta = 10 * math.log10(energy(1000)/energy(0))
        missing = sum(x < 1e-4 and y > 0.003 for x, y in zip(actual, expected))
        print(f"Duet {rate} bps: similarity {score:.5f}, after-voice delta {delta:.3f} dB, "
              f"unexpected silent blocks {missing}", flush=True)
        assert score > 0.94 and abs(delta) < 1.0 and missing == 0


def check_modes(page):
    """Real Opus encoding only. No claims about any call client's preprocessing."""
    root = Path(__file__).resolve().parents[1]
    with wave.open(str(root / "docs/SameHear-Beta5-modes-24s.wav"), "rb") as f:
        assert (f.getframerate(), f.getnchannels(), f.getsampwidth(), f.getnframes()) == (48000, 1, 2, 24*48000)
        source = array('f', (n / 32768 for n in array('h', f.readframes(f.getnframes()))))

    def levels(samples):
        # Avoid codec start-up, tail padding and the edges of each fade.
        def db(start, end):
            region = samples[start*48000+4800:end*48000-4800]
            assert len(region) == (end-start)*48000-9600
            return 10 * math.log10(sum(x*x for x in region)/len(region))
        return [db(0,2), db(2,5), db(5,8)]

    measurements = {}
    for rate in [16000,32000,64000,96000]:
        modes = {}
        for index, name in enumerate(('original','protect','lift')):
            segment = source[index*8*48000:(index+1)*8*48000]
            returned = page.evaluate(ROUND_TRIP, {
                "encoded":base64.b64encode(segment).decode(),"bitrate":rate,"loss":""
            })
            assert returned["discarded"] == 0
            decoded = array('f', base64.b64decode(returned["encoded"]))
            modes[name] = levels(decoded)
        ref, safe, lift = (modes[k] for k in ('original','protect','lift'))
        assert abs(safe[0]-ref[0]) < 0.15 and abs(safe[1]-ref[1]) < 0.15
        assert abs(lift[0]-ref[0]) < 0.5 and 1.2 < lift[1]-ref[1] < 3.0
        assert min(safe[2],lift[2]) - ref[2] > 16
        measurements[str(rate)] = modes
        print(f"Modes {rate}: normal {lift[0]-ref[0]:+.3f} dB, quiet {lift[1]-ref[1]:+.3f} dB, "
              f"deliberate cancellation {safe[2]-ref[2]:+.3f} dB", flush=True)
    (root / "target/beta5-opus.json").write_text(json.dumps({
        "codec":"WebCodecs Opus 48kHz mono, isolated, no client or packet loss",
        "measurements_dbfs":["normal","quiet","deliberate cancellation"],
        "discarded_per_edge_ms":100,"bitrates_bps":measurements
    },indent=2)+"\n",encoding="utf-8")


def main():
    raw = subprocess.check_output([str(CHECK), "--reference-f32"])
    with sync_playwright() as pw:
        browser = pw.chromium.launch(channel="msedge", headless=True)
        page = browser.new_page(permissions=[])
        page.route("**/*", lambda r: r.fulfill(body="<!DOCTYPE html>", content_type="text/html"))
        page.goto("https://samehear.test/")
        for bitrate, loss in [(16000, ""), (32000, ""), (64000, ""), (96000, ""),
                              (32000, "compact"), (32000, "silence")]:
            result = page.evaluate(ROUND_TRIP, {
                "encoded": base64.b64encode(raw).decode(), "bitrate": bitrate, "loss": loss
            })
            pcm = base64.b64decode(result["encoded"])
            proc = subprocess.run([str(CHECK), "--analyze-f32"], input=pcm, capture_output=True)
            info = json.loads(proc.stdout)
            print(f"{bitrate} bps, {result['packets']} packets, {result['discarded']} lost, {len(pcm)//4} frames: {info}", flush=True)
            if loss:
                assert result["discarded"] == 5 and proc.returncode != 0
                assert info["problem"] == "interrupted"
                if loss == "silence":
                    assert 80 <= info["longestGapMs"] <= 120
                else:
                    assert -120 <= info["timingShiftMs"] <= -80
            else:
                assert proc.returncode == 0 and info["problem"] is None and info["longestGapMs"] == 0
            assert info["simulated"] and all(info[k] for k in ("music", "voice", "together", "afterVoice"))
        check_ducking(page)
        check_modes(page)
        browser.close()


if __name__ == "__main__":
    main()
