"""Studio's window on an X11 screen, for use-studio.sh. Needs python-xlib and pillow.

  linux-window.py wait TITLE      until Studio's window has this title (* and ? as in a shell)
  linux-window.py pid             of the program the window belongs to
  linux-window.py keys KEY...     Ctrl+a, Shift+Tab, F5; 6*Tab presses it 6 times
  linux-window.py text TEXT
  linux-window.py close           as the X in the title bar does
  linux-window.py shot FILE.png   the whole screen
  linux-window.py front           brings it to the front"""
import fnmatch, sys, time
from PIL import Image
from Xlib import X, XK, display
from Xlib.ext import xtest
from Xlib.protocol import event

d = display.Display()
root = d.screen().root
CLASS = "rhubarbhmi-studio"


def prop(window, name):
    p = window.get_full_property(d.intern_atom(name), X.AnyPropertyType)
    return p.value if p else []


def studio(window):
    return CLASS in (window.get_wm_class() or ())


def windows():
    return [w for w in (d.create_resource_object("window", i) for i in prop(root, "_NET_CLIENT_LIST")) if studio(w)]


def title(window):
    name = prop(window, "_NET_WM_NAME")
    return name.decode() if name else ""


def the_window():
    found = windows()
    if len(found) != 1:
        sys.exit(f"{len(found)} windows of Studio: {[title(w) for w in found]}")
    return found[0]


def in_front():
    """Otherwise the keys go to another program."""
    active = prop(root, "_NET_ACTIVE_WINDOW")
    return bool(active and active[0] and studio(d.create_resource_object("window", active[0])))


def tell(window, name, data):
    e = event.ClientMessage(window=window, client_type=d.intern_atom(name), data=(32, data))
    root.send_event(e, X.SubstructureRedirectMask | X.SubstructureNotifyMask)
    d.sync()


def press(symbol, held=()):
    if not in_front():
        sys.exit("Studio is not in front: it would not get the keys")
    code = d.keysym_to_keycode(symbol)
    if d.keycode_to_keysym(code, 0) != symbol:
        held = (*held, XK.XK_Shift_L)
    codes = [d.keysym_to_keycode(h) for h in held] + [code]
    for c in codes:
        xtest.fake_input(d, X.KeyPress, c)
    for c in reversed(codes):
        xtest.fake_input(d, X.KeyRelease, c)
    d.sync()


def main(what, *args):
    if what == "wait":
        end = time.monotonic() + 45
        while time.monotonic() < end:
            titles = [title(w) for w in windows()]
            if len(titles) == 1 and fnmatch.fnmatchcase(titles[0], args[0]):
                return print("Window:", titles[0])
            time.sleep(0.2)
        sys.exit(f"No window '{args[0]}', but {titles}")
    elif what == "pid":
        print(prop(the_window(), "_NET_WM_PID")[0])
    elif what == "keys":
        for a in args:
            times, _, key = a.rpartition("*")
            *held, key = key.split("+")
            held = [{"Ctrl": XK.XK_Control_L, "Shift": XK.XK_Shift_L}[h] for h in held]
            for _ in range(int(times or 1)):
                press(XK.string_to_keysym(key), held)
                time.sleep(0.4)
    elif what == "text":
        for c in args[0]:
            press(ord(c))
            time.sleep(0.05)
        time.sleep(0.4)
    elif what == "close":
        tell(the_window(), "_NET_CLOSE_WINDOW", [X.CurrentTime, 2, 0, 0, 0])
    elif what == "front":
        for _ in range(10):
            tell(the_window(), "_NET_ACTIVE_WINDOW", [2, X.CurrentTime, 0, 0, 0])
            time.sleep(1)
            if in_front():
                return
        sys.exit("Studio does not come to the front")
    elif what == "shot":
        g = root.get_geometry()
        i = root.get_image(0, 0, g.width, g.height, X.ZPixmap, 0xFFFFFFFF)
        Image.frombytes("RGB", (g.width, g.height), i.data, "raw", "BGRX").save(args[0])
    else:
        sys.exit(__doc__)


main(*sys.argv[1:])
