"""Taps on the touch screen of pi-computer.sh, with examples/Simulator_demo.hmiproj on it: a tap
must work where the picture shows the button, however the kiosk turned both.
Usage: touch.py QMP-SOCKET FOLDER-FOR-PICTURES. Needs pillow."""
import json, os, socket, sys, time
from PIL import Image

SHOTS = os.path.abspath(sys.argv[2])
ACTIVE, OTHER = (0x0B, 0x7F, 0xAB), (0x52, 0x60, 0x6D)
# On both screens of the project; the button of the screen that is shown has the ACTIVE color
MOTOR, VALUES, NOTHING = (116, 670), (316, 670), (1180, 690)

s = socket.socket(socket.AF_UNIX)
s.settimeout(60)
s.connect(sys.argv[1])
f = s.makefile("rw")
f.readline()


def cmd(name, **arguments):
    f.write(json.dumps({"execute": name, "arguments": arguments}) + "\n")
    f.flush()
    while True:
        r = json.loads(f.readline())
        if "error" in r:
            sys.exit(r["error"]["desc"])
        if "return" in r:
            return


def picture(name="touch"):
    path = f"{SHOTS}/{name}.png"
    if os.path.exists(path):
        os.remove(path)
    cmd("screendump", filename=path, format="png")
    return Image.open(path).convert("RGB")


def glass(x, y):
    """The point of the glass (720x1280) that shows this point of the page (1280x720)."""
    return (719 - y, x) if top_is_right else (y, 1279 - x)


def screen(p):
    """Which screen of the project this is, by the colors of its two buttons."""
    def near(a, b):
        return all(abs(i - j) < 14 for i, j in zip(a, b))
    motor, values = p.getpixel(glass(40, 670)), p.getpixel(glass(240, 670))
    if near(motor, ACTIVE) and near(values, OTHER):
        return "Main"
    if near(motor, OTHER) and near(values, ACTIVE):
        return "Values"
    return f"neither ({motor}, {values})"


def tap(at):
    x, y = glass(*at)
    def finger(kind, axis="x", value=0):
        return {"type": "mtt", "data": {"type": kind, "slot": 0, "tracking-id": -1 if kind == "end" else 5,
                                        "axis": axis, "value": value}}
    def touching(on):
        return {"type": "btn", "data": {"down": on, "button": "touch"}}
    cmd("input-send-event", events=[finger("begin"), touching(True), finger("data", "x", x * 32767 // 719),
                                    finger("data", "y", y * 32767 // 1279)])
    time.sleep(0.3)
    cmd("input-send-event", events=[finger("end"), touching(False)])


def shows(want, seconds):
    end = time.monotonic() + seconds
    while True:
        got = screen(picture())
        if got == want or time.monotonic() > end:
            return got
        time.sleep(2)


def check(good, text):
    print("PASS" if good else "FAIL", text, flush=True)
    if not good:
        picture("touch-failed")
        sys.exit(1)


cmd("qmp_capabilities")
end = time.monotonic() + 90
while True:
    p = picture("touch")
    if p.size != (720, 1280):
        check(False, f"the screen is not upright: {p.size}")
    # The page's top has a dark bar over its whole width; it lies along one side of the glass
    left, right = (sum(sum(p.getpixel((x, y))) for y in range(20, 420, 8)) / 150 for x in (12, 707))
    top_is_right = right < left
    if min(left, right) < 90 < 180 < max(left, right) and screen(p) == "Main":
        break
    if time.monotonic() > end:
        check(False, "the demo's first screen does not appear")
    time.sleep(2)
print(f"The page's top is at the {'right' if top_is_right else 'left'} side of the glass")
picture("touch-1-main")
tap(NOTHING)
time.sleep(8)
got = screen(picture())
check(got == "Main", f"a tap beside the buttons changes nothing: {got}")
tap(VALUES)
got = shows("Values", 60)
picture("touch-2-values")
check(got == "Values", f"a tap on Values opens it: {got}")
tap(MOTOR)
got = shows("Main", 60)
picture("touch-3-main")
check(got == "Main", f"a tap on Motor goes back: {got}")
os.remove(f"{SHOTS}/touch.png")
