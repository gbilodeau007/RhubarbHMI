# Runs a project's scripts for the RhubarbHMI runtime, one after the other. The two talk
# in lines of JSON; the runtime reads and writes the tags.
import sys

# A script's own modules, beside its files, must not stand in for Python's.
beside = "" in sys.path
if beside:
    sys.path.remove("")
import json, os, queue, threading, traceback

if beside:
    sys.path.append("")

from_runtime = os.fdopen(os.dup(0), "r", encoding="utf-8")
to_runtime = os.fdopen(os.dup(1), "w", encoding="utf-8")
# What scripts and programs they start read or print must not get in between.
os.dup2(os.open(os.devnull, os.O_RDONLY), 0)
os.dup2(2, 1)

out_lock, call_lock = threading.Lock(), threading.Lock()
jobs, answers = queue.Queue(), queue.Queue()


def send(**message):
    text = json.dumps(message, allow_nan=False)
    with out_lock:
        to_runtime.write(text + "\n")
        to_runtime.flush()


def listen():
    for line in from_runtime:
        message = json.loads(line)
        (jobs if "run" in message or "scripts" in message else answers).put(message)
    # The runtime is gone.
    os._exit(0)


def call(**message):
    with call_lock:
        send(**message)
        answer = answers.get()
    if "error" in answer:
        raise HmiError(answer["error"])
    return answer


class HmiError(Exception):
    """A tag that can't be read or written."""


class Tags:
    def _read(self, name):
        answer = call(t="read", tag=name)
        value = answer.get("value")
        # Numbers that JSON can't hold come as text.
        if isinstance(value, str) and answer["type"] != "String":
            value = float(value) if answer["type"] in ("Real", "LReal") else int(value)
        return value

    def __getitem__(self, name):
        value = self._read(name)
        if value is None:
            raise HmiError(f"'{name}' has no value now: no connection to the PLC, or the PLC doesn't have it")
        return value

    def get(self, name, default=None):
        value = self._read(name)
        return default if value is None else value

    def __setitem__(self, name, value):
        if not isinstance(value, (bool, int, float, str)):
            raise TypeError(f"'{name}' can't be set to a {type(value).__name__}")
        if isinstance(value, float) and value - value != 0:
            raise ValueError(f"'{name}' can't be set to {value}")
        call(t="write", tag=name, value=value)


class Printed:
    """Sends what is printed to the runtime, line by line."""

    encoding, errors = "utf-8", "replace"

    def __init__(self):
        self.rest = ""

    def write(self, text):
        *lines, self.rest = (self.rest + str(text)).split("\n")
        for line in lines:
            send(t="print", text=line)
        return len(text)

    def flush(self):
        if self.rest:
            self.write("\n")

    def isatty(self):
        return False


class Event:
    def __init__(self, values):
        self.__dict__.update(values)

    def __repr__(self):
        return "Event(" + ", ".join(f"{k}={v!r}" for k, v in self.__dict__.items() if v is not None) + ")"


def describe(e, name):
    """The error with the line of the script it comes from."""
    if isinstance(e, SyntaxError) and e.filename == f"<{name}>":
        return e.lineno, f"{type(e).__name__}: {e.msg}"
    lines = [f.lineno for f in traceback.extract_tb(e.__traceback__) if f.filename == f"<{name}>"]
    kind = "" if isinstance(e, HmiError) else type(e).__name__ + ": "
    return (lines[-1] if lines else None), f"{kind}{e}"


threading.Thread(target=listen, daemon=True).start()
sys.stdout = Printed()
tags, shared, compiled, failed = Tags(), {}, {}, {}
for name, code in jobs.get()["scripts"].items():
    try:
        compiled[name] = compile(code, f"<{name}>", "exec", dont_inherit=True)
    except (SyntaxError, ValueError) as e:
        failed[name] = describe(e, name)
send(t="loaded", failed=failed, version=sys.version.split()[0])

while True:
    job = jobs.get()
    name, failure = job["run"], None
    if name in failed:
        failure = failed[name]
    else:
        space = {
            "__name__": name, "tags": tags, "shared": shared, "event": Event(job["event"]), "HmiError": HmiError,
            "show_screen": lambda screen: call(t="screen", screen=str(screen)) and None,
            "message": lambda text: send(t="message", text=str(text)),
        }
        try:
            exec(compiled[name], space)
        except SystemExit:
            pass
        except BaseException as e:
            failure = describe(e, name)
    sys.stdout.flush()
    send(t="done", failure=failure)
