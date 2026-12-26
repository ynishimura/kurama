# /// script
# requires-python = ">=3.12"
# dependencies = ["pyte==0.8.2"]
# ///
"""Record the screens the site and the README show: site/screens.json.

docs/assets/demo/setup.sh builds the sandbox and says how to run this. Each
tour of tours.json starts kurama on a pseudo terminal and presses the keys of
one step after the other, in a wide terminal and in one that fits a phone. What
is kept is the screen after every key, as the lines that changed, so the page
plays what kurama drew and draws nothing itself.

Nothing is sent to a provider: a server in this process stands for GitHub. Only
the public description of its API is fetched, once for each sandbox.
"""

import codecs
import fcntl
import json
import os
import pty
import select
import shutil
import signal
import struct
import subprocess
import sys
import termios
import threading
import time
import urllib.request
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

import pyte

HERE = Path(__file__).resolve().parent
SCREENS = HERE.parents[2] / "site" / "screens.json"
SIZES = {"wide": (120, 28), "narrow": (48, 26)}
KEYS = {
    "Enter": "\r", "Esc": "\x1b", "Tab": "\t", "↑": "\x1b[A", "↓": "\x1b[B", "Ctrl K": "\x0b", "Ctrl S": "\x13",
}
QUIET = 0.6  # seconds without a change: the screen is drawn

ISSUES = [
    {"number": 128, "title": "Retry a payment that timed out", "state": "open", "comments": 4},
    {"number": 121, "title": "Order export misses the last day", "state": "open", "comments": 2},
    {"number": 117, "title": "Speed up the search for members", "state": "open", "comments": 7},
]
ANSWERS = {
    "/user": {"login": "akari", "id": 1001, "name": "Akari", "public_repos": 28, "followers": 64},
    "/user/issues": ISSUES,
    "/repos/akari/shop/issues": ISSUES,
}


class GitHub(BaseHTTPRequestHandler):
    """`https://<host>/<path>` of the test build arrives as `/<host>/<path>`."""

    description = b""

    def do_GET(self) -> None:
        host, _, path = self.path[1:].partition("/")
        if host == "raw.githubusercontent.com":
            body = self.description
        else:
            body = json.dumps(ANSWERS["/" + path.partition("?")[0]]).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json; charset=utf-8")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, *_: object) -> None:
        pass


class Terminal:
    def __init__(self, command: str, home: Path, environment: dict, size: tuple[int, int]):
        columns, rows = size
        self.screen = pyte.Screen(columns, rows)
        self.stream = pyte.Stream(self.screen)
        self.decode = codecs.getincrementaldecoder("utf-8")("replace").decode
        self.pid, self.fd = pty.fork()
        if self.pid == 0:
            time.sleep(0.2)  # until the size is set
            os.chdir(home / "work" if (home / "work").is_dir() else home)
            os.execve("/bin/sh", ["sh", "-c", command], environment)
        fcntl.ioctl(self.fd, termios.TIOCSWINSZ, struct.pack("HHHH", rows, columns, 0, 0))

    def read(self, seconds: float) -> bool:
        """Draw what arrives within `seconds`. False once the program ended."""
        end = time.time() + seconds
        while (left := end - time.time()) > 0:
            if not select.select([self.fd], [], [], left)[0]:
                break
            data = os.read(self.fd, 65536)
            if not data:
                return False
            if b"\x1b]11;?" in data:  # it asks for the background: a dark one
                os.write(self.fd, b"\x1b]11;rgb:1616/1616/1a1a\x1b\\")
            text = self.decode(data)
            for change in ("\x1b[?1049h", "\x1b[?1049l"):  # pyte has no second screen
                text = text.replace(change, "\x1b[0m\x1b[2J\x1b[H")
            self.stream.feed(text)
        return True

    def text(self) -> str:
        return "\n".join(self.screen.display)

    def settle(self, expected: str) -> None:
        """Wait until `expected` is there and nothing changes any more."""
        end, last, shown = time.time() + 40, time.time(), None
        running = True
        while running and time.time() < end:
            running = self.read(0.1)
            if self.text() != shown:
                last, shown = time.time(), self.text()
            elif time.time() - last > QUIET and expected in shown:
                return
        if expected not in self.text():
            sys.exit(f"{expected!r} did not appear:\n{self.text()}")

    def lines(self) -> list[list[tuple]]:
        """The screen as runs of one style: (text, foreground, background, bold)."""
        lines = []
        for y in range(self.screen.lines):
            runs = []
            for x in range(self.screen.columns):
                cell = self.screen.buffer[y][x]
                fg, bg = (cell.bg, cell.fg) if cell.reverse else (cell.fg, cell.bg)
                if runs and runs[-1][1:] == (fg, bg, cell.bold):
                    runs[-1] = (runs[-1][0] + cell.data, *runs[-1][1:])
                else:
                    runs.append((cell.data, fg, bg, cell.bold))
            if runs[-1][2] == "default":
                runs[-1] = (runs[-1][0].rstrip(), *runs[-1][1:])
            lines.append([run for run in runs if run[0]])
        return lines

    def close(self) -> None:
        os.kill(self.pid, signal.SIGKILL)
        os.close(self.fd)
        os.waitpid(self.pid, 0)


class Styles:
    """Each style once, named by its place in the list."""

    def __init__(self) -> None:
        self.known: dict[tuple, int] = {}

    def of(self, run: tuple) -> list:
        text, *style = run
        return [text, self.known.setdefault(tuple(style), len(self.known))]

    def listed(self) -> list[list]:
        return [[fg, bg, int(bold)] for fg, bg, bold in self.known]


def record(tour: dict, home: Path, environment: dict, size: tuple[int, int], styles: Styles) -> list:
    """For each step the frames that lead to it; a frame is the changed lines."""
    terminal = Terminal(tour["command"], home, environment, size)
    before: list = [[] for _ in range(size[1])]
    steps = []
    for step in tour["steps"]:
        frames = []

        def keep() -> None:
            nonlocal before
            now = terminal.lines()
            changed = {y: [styles.of(run) for run in line] for y, line in enumerate(now) if line != before[y]}
            if changed:
                frames.append(changed)
            before = now

        for item in step["send"]:
            for part in [KEYS[item]] if item in KEYS else item:
                os.write(terminal.fd, part.encode())
                terminal.read(0.06)
                if item not in KEYS:
                    keep()
        terminal.settle(step["expect"])
        keep()
        steps.append(frames)
    terminal.close()
    return steps


def describe_github(sandbox: Path) -> bytes:
    kept = sandbox / "github.json"
    if not kept.exists():
        config = (sandbox / "home/.config/kurama/config.toml").read_text()
        url = next(line.split('"')[1] for line in config.splitlines() if line.startswith("openapi"))
        with urllib.request.urlopen(url) as answer:
            kept.write_bytes(answer.read())
    return kept.read_bytes()


def main() -> None:
    sandbox = Path(sys.argv[1] if len(sys.argv) > 1 else "/tmp/kurama-demo")
    GitHub.description = describe_github(sandbox)
    server = ThreadingHTTPServer(("127.0.0.1", 0), GitHub)
    threading.Thread(target=server.serve_forever, daemon=True).start()

    def environment(home: Path) -> dict:
        return {
            "HOME": str(home), "PATH": f"{sandbox}/bin:/usr/bin:/bin", "TERM": "xterm-256color",
            "COLORTERM": "truecolor", "LANG": "en_US.UTF-8", "SHELL": "/bin/zsh",
            "KURAMA_TEST_PROVIDER_ENDPOINT": f"http://127.0.0.1:{server.server_port}",
            "KURAMA_TEST_PASTED_KEYS_FILE": str(home / "keys.json"),
            "KURAMA_TEST_TOKEN_STORE_FILE": str(home / "tokens.json"),
            "KURAMA_TEST_SESSION_CACHE_FILE": str(home / "sessions.json"),
            "KURAMA_TEST_KEYCHAIN_SECRET_DIR": str(home),
        }

    script = json.loads((HERE / "tours.json").read_text())
    home = sandbox / "home"
    for command in script.pop("agent_runs"):  # what the audit tour shows
        print("$", command, flush=True)
        subprocess.run(["/bin/sh", "-c", command], cwd=home / "work", stdin=subprocess.DEVNULL, check=False,
                       env=environment(home) | {"KURAMA_AGENT": "1"})

    styles = Styles()
    for tour in script["tours"]:
        place = sandbox / tour.pop("home", "home")
        tour["sizes"] = SIZES | tour.get("sizes", {})
        for name, size in tour["sizes"].items():
            if place.name == "new":  # each size starts with nothing
                shutil.rmtree(place)
                place.mkdir()
            frames = record(tour, place, environment(place), size, styles)
            for step, kept in zip(tour["steps"], frames, strict=True):
                step[name] = kept
        for step in tour["steps"]:
            del step["expect"]
        print(f"{tour['id']}: {len(tour['steps'])} steps", flush=True)
    script["styles"] = styles.listed()
    SCREENS.write_text(json.dumps(script, ensure_ascii=False, separators=(",", ":")) + "\n")


main()
