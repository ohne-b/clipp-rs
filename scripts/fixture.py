"""Animated local WGC target with a synchronized corner marker and 880 Hz speaker pulse."""
import math
import os
import struct
import sys
import tempfile
import time
import tkinter as tk
import wave
import winsound

title = sys.argv[1]
root = tk.Tk()
root.title(title)
root.geometry("1920x1080+0+0")
root.overrideredirect(True)
canvas = tk.Canvas(root, width=1920, height=1080, bg="#162334", highlightthickness=0)
canvas.pack(fill="both", expand=True)
canvas.create_text(70, 265, text="clipp-rs capture fixture", anchor="w", fill="#ffffff", font=("Segoe UI", 30))
bar = canvas.create_rectangle(0, 360, 140, 540, fill="#94d5e5", outline="")
marker = canvas.create_rectangle(0, 0, 240, 150, fill="black", outline="")
clock = canvas.create_text(70, 580, text="", anchor="w", fill="#a8bacb", font=("Consolas", 24))
tone = tempfile.NamedTemporaryFile(suffix=".wav", delete=False)
tone.close()
with wave.open(tone.name, "wb") as w:
    w.setparams((1, 2, 48000, 0, "NONE", ""))
    w.writeframes(b"".join(struct.pack("<h", int(2600 * math.sin(i * 2 * math.pi * 880 / 48000))) for i in range(9600)))

start = time.perf_counter()
previous = -1
def update():
    global previous
    if os.path.isfile(os.environ.get("CLIPP_FIXTURE_GATE","")):
        root.after(100,update)
        return
    t = time.perf_counter() - start
    tick = int(t / 2)
    if tick != previous:
        previous = tick
        if os.environ.get("CLIPP_FIXTURE_SOUND") == "1":
            winsound.PlaySound(tone.name, winsound.SND_FILENAME | winsound.SND_ASYNC | winsound.SND_NODEFAULT)
    x = int(800 + 790 * math.sin(t))
    canvas.coords(bar, x, 360, x + 140, 540)
    canvas.itemconfigure(marker, fill="white" if t % 2 < 0.2 else "black")
    canvas.itemconfigure(clock, text=f"{t:.2f} s")
    root.after(16, update)
root.protocol("WM_DELETE_WINDOW", root.destroy)
try:
    update()
    root.mainloop()
finally:
    winsound.PlaySound(None, 0)
    os.unlink(tone.name)
