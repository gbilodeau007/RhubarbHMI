"""Whether one of these pictures shows the project's screen. Needs pillow.
Usage: pictures-show.py PICTURE.png..."""
import os, runpy, sys

drawn = runpy.run_path(os.path.join(os.path.dirname(os.path.abspath(__file__)), "safari-shows.py"))["drawn"]
best = 0
for path in sys.argv[1:]:
    part = drawn(path) if os.path.exists(path) else 0
    print(f"{path}: {part:.0f} % is the project's screen", flush=True)
    best = max(best, part)
sys.exit(best < 30)
