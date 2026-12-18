"""Run on Ubuntu via SSH. Input is two length-prefixed WAVs."""
import os, sys, struct, tempfile, wave, json

def read_track(src, target):
    size, = struct.unpack(">Q", src.read(8))
    if not 44 <= size <= 4_294_967_295:
        raise ValueError("Invalid WAV length")
    while size:
        block = src.read(min(size, 65536))
        if not block:
            raise EOFError("Incomplete audio")
        target.write(block)
        size -= len(block)
    target.seek(0)
    with wave.open(target, "rb") as wav:
        if wav.getnchannels()!=1 or wav.getsampwidth()!=2:
            raise ValueError("Expected mono PCM16")
        count = wav.getnframes()
    target.seek(0)
    return count

def process(src, model):
    rows = []
    for label in ("You", "Them"):
        with tempfile.TemporaryFile(suffix=".wav") as f:
            if read_track(src, f):
                segments, _ = model.transcribe(f, beam_size=1, vad_filter=True,
                                               condition_on_previous_text=False)
                rows.extend((s.start,label,s.text.strip()) for s in segments if s.text.strip())
    return sorted(rows, key=lambda x:x[0])

if __name__ == "__main__":
    from faster_whisper import WhisperModel
    model = WhisperModel(os.getenv("MEETING_MODEL","small"), device="cpu",
                         compute_type="int8", local_files_only=True)
    print(json.dumps(process(sys.stdin.buffer,model)))
