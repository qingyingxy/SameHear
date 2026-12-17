"""Build the 30 s listening reference from the two isolated synthetic stems."""

from array import array
from pathlib import Path
import sys
import wave


def main() -> None:
    docs = Path(__file__).resolve().parents[1] / "docs"
    with wave.open(str(docs / "SameHear-call-60s.wav"), "rb") as source:
        if source.getparams()[:4] != (1, 2, 48_000, 60 * 48_000):
            raise ValueError("Expected the 60 s mono PCM16 reference at 48 kHz")
        voice = array("h", source.readframes(10 * 48_000))
        music = array("h", source.readframes(10 * 48_000))
    if sys.byteorder != "little":
        voice.byteswap()
        music.byteswap()
    if len(voice) != 480_000 or len(music) != 480_000 or not any(voice) or not any(music):
        raise ValueError("Missing voice or accompaniment")

    # Keep speech at unity. Quantize the accompaniment independently so that
    # subtracting it restores the exact same speech samples in all sections.
    pcm = voice[:]
    for percent in (40, 20):
        pcm.extend(v + round(m * percent / 100) for v, m in zip(voice, music, strict=True))
    if sys.byteorder != "little":
        pcm.byteswap()
    target = docs / "SameHear-voice-30s.wav"
    with wave.open(str(target), "wb") as output:
        output.setparams((1, 2, 48_000, len(pcm), "NONE", "not compressed"))
        output.writeframes(pcm.tobytes())
    print(target)


if __name__ == "__main__":
    main()
