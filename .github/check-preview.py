"""Checks Studio's preview of examples/Scripts_and_animations.hmiproj from outside:
the runtime, the web browser that Studio opened, Python, a script and the made-up values.
Needs the websockets package. Usage: check-preview.py http://127.0.0.1:PORT/"""
import asyncio, json, sys, time, urllib.request
from websockets import connect

URL = sys.argv[1].rstrip("/")
failed = 0


def ok(good, text):
    global failed
    failed += not good
    print("PASS" if good else "FAIL", text, flush=True)


def get(path):
    with urllib.request.urlopen(URL + path, timeout=5) as r:
        return r.read().decode()


def browser_draws():
    """The page says so itself every 2 seconds, from requestAnimationFrame."""
    end = time.monotonic() + 40
    while time.monotonic() < end:
        if json.loads(get("/device.json"))["panel"]:
            return True
        time.sleep(1)
    return False


async def use_it():
    values, notices = {}, []
    async with connect(URL.replace("http", "ws") + "/ws", origin=URL) as ws:
        async def read():
            async for m in ws:
                m = json.loads(m)
                if m["type"] == "hello":
                    ok(m["note"] == "Preview: simulated values", f"note: {m['note']}")
                elif m["type"] == "values":
                    values.update(m["tags"])
                elif m["type"] == "notice":
                    notices.append(m["text"])
        reader = asyncio.create_task(read())

        async def until(test, seconds=10):
            end = time.monotonic() + seconds
            while time.monotonic() < end:
                try:
                    if test():
                        return True
                except KeyError:
                    pass
                await asyncio.sleep(0.1)
            return False

        async def click(name):
            b = {"screen": "Main", "object": name}
            await ws.send(json.dumps({"type": "press", **b}))
            await asyncio.sleep(0.1)
            await ws.send(json.dumps({"type": "release", "click": True, **b}))

        v = lambda tag: values[tag]["v"]
        ok(await until(lambda: v("Sine") is not None and v("Speed_Setpoint") is not None), "values arrive")
        sine = v("Sine")
        ok(await until(lambda: v("Sine") != sine), "and change")
        speed = v("Speed_Setpoint")
        await click("Faster")
        ok(await until(lambda: v("Speed_Setpoint") == speed + 10), "Faster: the script adds 10")
        await click("Report")
        ok(await until(lambda: any(n.startswith("Speed ") and n.endswith(" starts") for n in notices)), f"Report: {notices}")
        reader.cancel()


ok("<html" in get("/").lower(), "the page")
info = json.loads(get("/device.json"))
ok(info["project"] == "Scripts and animations", f"project: {info['project']}")
ok(info["scripts"] is None, f"problem with scripts: {info['scripts']}")
ok(browser_draws(), "the web browser shows the page and draws it")
asyncio.run(use_it())
sys.exit(failed > 0)
