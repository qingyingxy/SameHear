"""Build the standalone, local listening comparison from the release test fixtures."""
from base64 import b64encode
import json
from pathlib import Path
import wave

ROOT = Path(__file__).resolve().parents[1]
DOCS = ROOT / "docs"
OUT = ROOT / "artifacts" / "SameHear-Beta5-离线试听.html"


def takes(path: Path, duration: int, count: int):
    with wave.open(str(path)) as wav:
        if (wav.getframerate(), wav.getsampwidth(), wav.getnchannels(), wav.getnframes()) != (
            48000, 2, 1, duration * 48000 * count
        ):
            raise ValueError(f"Unexpected format or duration in {path}")
        items = [wav.readframes(48000 * duration) for _ in range(count)]
        if any(len(take) != duration * 96000 for take in items):
            raise ValueError(f"Truncated audio in {path}")
        return items


def build():
    unprocessed, old = takes(DOCS / "SameHear-ducking-20s.wav", 10, 2)
    same, new = takes(DOCS / "SameHear-Beta5-ducking-20s.wav", 10, 2)
    if unprocessed != same or old == new:
        raise ValueError("Need matched, distinguishable takes")
    modes = takes(DOCS / "SameHear-Beta5-modes-24s.wav", 8, 3)
    audio = [[b64encode(pcm).decode("ascii") for pcm in scene]
             for scene in [[unprocessed, old, new], modes]]
    page = Path(__file__).with_suffix(".html").read_text(encoding="utf-8")
    icon = b64encode((ROOT / "src/mark.svg").read_bytes()).decode("ascii")
    page = page.replace("__ICON__", icon).replace("__SAMPLES__", json.dumps(audio))
    OUT.parent.mkdir(exist_ok=True)
    OUT.write_text(page, encoding="utf-8")
    print(OUT, OUT.stat().st_size, "bytes")


if __name__ == "__main__":
    build()
