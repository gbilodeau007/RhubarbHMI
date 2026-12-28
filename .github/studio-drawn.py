"""Whether Studio has drawn itself in this picture: the chosen screen in its tree has egui's
highlight color, light or dark. Needs pillow. Usage: studio-drawn.py PICTURE.png"""
import sys
from PIL import Image

i = Image.open(sys.argv[1]).convert("RGB")
marked = sum(n for n, c in i.getcolors(1 << 24) if c in ((144, 209, 255), (0, 92, 128)))
print(f"{sys.argv[1]}: {marked} highlighted points")
sys.exit(marked < 200)
