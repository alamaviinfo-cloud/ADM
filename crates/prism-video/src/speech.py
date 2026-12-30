# Runs inside the speech environment: a 16 kHz mono WAV in, one JSON line per sentence out.
import json, sys, wave
import numpy as np
from pywhispercpp.model import Model

model, audio, language = sys.argv[1:4]
with wave.open(audio) as w:
    data = np.frombuffer(w.readframes(w.getnframes()), np.int16).astype(np.float32) / 32768

def say(**kw):
    print(json.dumps(kw), flush=True)

def sentence(s):
    say(start=s.t0 / 100, end=s.t1 / 100, text=s.text.strip())

m = Model(model, print_progress=False, print_realtime=False)
if language == "auto":
    (language, _), _ = m.auto_detect_language(data)
say(language=language)
# Each half minute on its own: a wrong guess isn't repeated for the rest of the file.
m.transcribe(data, language=language, no_context=True, new_segment_callback=sentence)
say(done=True)
