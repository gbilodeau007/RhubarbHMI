"""Whether Safari really shows the preview: a page can be connected and still look empty.

GitHub's Macs draw no web pages on their screen, not even a plain one, so a screenshot tells
nothing. This takes pictures in two other ways: with Safari's remote control (safaridriver), and
with macOS's own WebKit (webkit-picture.swift). Each first shows a plain page. Where that is
drawn, the preview must be too; a way that can't even draw the plain page tells nothing.
Needs pillow. Usage: safari-shows.py URL FOLDER WEBKIT_PICTURE_PROGRAM"""
import base64, json, subprocess, sys, time, urllib.error, urllib.parse, urllib.request
from PIL import Image

DRIVER = "http://127.0.0.1:4445"
PLAIN = "data:text/html," + urllib.parse.quote(
    '<title>Plain</title><body style="margin:0;background:#1f2933"><svg width="1000" height="600"><rect width="1000" height="600" fill="#e6e8ec"/></svg>')


def drawn(path):
    """The part of the picture, in percent, with the screen's background #e6e8ec."""
    i = Image.open(path).convert("RGB")
    i.thumbnail((400, 400), Image.Resampling.NEAREST)
    b = i.tobytes()
    near = sum(abs(b[k] - 0xE6) < 10 and abs(b[k + 1] - 0xE8) < 10 and abs(b[k + 2] - 0xEC) < 10 for k in range(0, len(b), 3))
    return 100 * near * 3 / len(b)


def ask(method, path, body=None):
    data = None if body is None else json.dumps(body).encode()
    r = urllib.request.Request(DRIVER + path, data, {"Content-Type": "application/json"}, method=method)
    try:
        with urllib.request.urlopen(r, timeout=40) as answer:
            return json.load(answer)["value"]
    except urllib.error.HTTPError as e:
        raise RuntimeError(e.read().decode()[:500]) from None


def with_safari(url, picture):
    driver = subprocess.Popen(["safaridriver", "-p", "4445"])
    try:
        time.sleep(3)
        session = "/session/" + ask("POST", "/session", {"capabilities": {"alwaysMatch": {"browserName": "safari"}}})["sessionId"]
        try:
            ask("POST", session + "/url", {"url": url})
            time.sleep(4)
            with open(picture, "wb") as f:
                f.write(base64.b64decode(ask("GET", session + "/screenshot")))
        finally:
            ask("DELETE", session)
    finally:
        driver.terminate()
        driver.wait()


def with_webkit(url, picture):
    subprocess.run([sys.argv[3], url, picture], check=True, timeout=40)


def main():
    url, folder = sys.argv[1:3]
    good = bad = 0
    for name, take in [("safari", with_safari), ("webkit", with_webkit)]:
        parts = []
        for page, address in [("plain", PLAIN), ("preview", url)]:
            picture = f"{folder}/6-{name}-{page}.png"
            try:
                take(address, picture)
                parts.append(drawn(picture))
            except Exception as e:
                print(f"{name}, {page}: {type(e).__name__}: {e}")
                break
            print(f"{name}, {page}: {parts[-1]:.0f} % drawn", flush=True)
            if parts[-1] < 30:
                break
        if parts and parts[0] >= 30:
            shown = len(parts) == 2 and parts[1] >= 30
            good, bad = good + shown, bad + (not shown)
        else:
            print(f"{name}: can't tell, not even the plain page is drawn")
    if bad:
        print("::error::A plain page is drawn, but the preview is not")
    elif not good:
        print("::warning::No way to take pictures of web pages works on this Mac: whether the preview is visible was not checked")
    return bad > 0


if __name__ == "__main__":
    sys.exit(main())
