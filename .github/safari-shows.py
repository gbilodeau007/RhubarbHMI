"""Whether Safari really shows the preview: a page can be connected and still look empty.
Takes Safari's own picture of the page (through safaridriver), then looks for the gray of the
project's screen in it. Needs pillow. Usage: safari-shows.py URL PICTURE.png
Or: safari-shows.py --look PICTURE.png, only to look at a picture."""
import base64, json, subprocess, sys, time, urllib.request
from PIL import Image

DRIVER = "http://127.0.0.1:4445"


def drawn(path):
    """The part of the picture, in percent, with the screen's background #e6e8ec."""
    i = Image.open(path).convert("RGB")
    i.thumbnail((400, 400), Image.Resampling.NEAREST)
    points = list(i.getdata())
    return 100 * sum(all(abs(a - b) < 10 for a, b in zip(p, (0xE6, 0xE8, 0xEC))) for p in points) / len(points)


def ask(method, path, body=None):
    data = None if body is None else json.dumps(body).encode()
    r = urllib.request.Request(DRIVER + path, data, {"Content-Type": "application/json"}, method=method)
    with urllib.request.urlopen(r, timeout=40) as answer:
        return json.load(answer)["value"]


if sys.argv[1] == "--look":
    print(f"{sys.argv[2]}: {drawn(sys.argv[2]):.0f} % is the project's screen")
    sys.exit()
url, picture = sys.argv[1:]
driver = subprocess.Popen(["safaridriver", "-p", "4445"])
try:
    time.sleep(3)
    session = "/session/" + ask("POST", "/session", {"capabilities": {"alwaysMatch": {"browserName": "safari"}}})["sessionId"]
    try:
        ask("POST", session + "/url", {"url": url})
        time.sleep(4)
        with open(picture, "wb") as f:
            f.write(base64.b64decode(ask("GET", session + "/screenshot")))
        state = """const s = document.getElementById("screen"), b = s.getBoundingClientRect();
            return [document.title, s.childElementCount, b.width, b.height, document.getElementById("note").textContent, navigator.userAgent]"""
        print(ask("POST", session + "/execute/sync", {"script": state, "args": []}))
    finally:
        ask("DELETE", session)
finally:
    driver.terminate()
part = drawn(picture)
print(f"Safari's picture: {part:.0f} % is the project's screen")
sys.exit(part < 30)
