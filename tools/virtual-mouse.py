"""A mouse for a wlroots compositor, through zwlr_virtual_pointer_v1, with no library.

Usage: python tools/virtual-mouse.py <width> <height> <step> [...]

Steps: `move:X,Y`, `click`, `right`, `wheel:N` (notches, down is positive), `wait:MS`.
The device stays connected for the whole run, so the seat keeps its pointer.
"""
import os
import socket
import struct
import sys
import time

BUTTONS = {"click": 0x110, "right": 0x111}


class Wire:
    def __init__(self):
        path = os.path.join(os.environ["XDG_RUNTIME_DIR"], os.environ["WAYLAND_DISPLAY"])
        self.socket = socket.socket(socket.AF_UNIX)
        self.socket.connect(path)
        self.next_id = 2
        self.data = b""

    def new_id(self):
        self.next_id += 1
        return self.next_id - 1

    def send(self, target, opcode, body=b""):
        self.socket.sendall(struct.pack("=II", target, (8 + len(body)) << 16 | opcode) + body)

    def events(self):
        while True:
            while len(self.data) < 8 or len(self.data) < struct.unpack_from("=I", self.data, 4)[0] >> 16:
                got = self.socket.recv(65536)
                if not got:
                    sys.exit("the compositor closed the connection")
                self.data += got
            target, word = struct.unpack_from("=II", self.data)
            size = word >> 16
            body, self.data = self.data[8:size], self.data[size:]
            yield target, word & 0xFFFF, body

    def sync(self):
        """Waits until the compositor has read everything; returns the events on the way."""
        callback, seen = self.new_id(), []
        self.send(1, 0, struct.pack("=I", callback))
        for target, opcode, body in self.events():
            if target == 1 and opcode == 0:
                sys.exit(f"protocol error: {body[12:].decode(errors='replace')}")
            if target == callback:
                return seen
            seen.append((target, opcode, body))


def string(text):
    raw = text.encode() + b"\0"
    return struct.pack("=I", len(raw)) + raw + b"\0" * (-len(raw) % 4)


def fixed(value):
    return struct.pack("=i", round(value * 256))


def now_ms():
    return int(time.monotonic() * 1000) & 0xFFFFFFFF


def main():
    width, height = int(sys.argv[1]), int(sys.argv[2])
    wire = Wire()
    registry = wire.new_id()
    wire.send(1, 1, struct.pack("=I", registry))
    manager = None
    for target, opcode, body in wire.sync():
        if target == registry and opcode == 0:
            name, length = struct.unpack_from("=II", body)
            if body[8 : 8 + length - 1] == b"zwlr_virtual_pointer_manager_v1":
                manager = wire.new_id()
                wire.send(registry, 0, struct.pack("=I", name) + string("zwlr_virtual_pointer_manager_v1") + struct.pack("=II", 1, manager))
    if manager is None:
        sys.exit("the compositor has no virtual pointer")
    mouse = wire.new_id()
    wire.send(manager, 0, struct.pack("=II", 0, mouse))
    wire.sync()
    time.sleep(0.5)
    for step in sys.argv[3:]:
        kind, _, value = step.partition(":")
        if kind == "move":
            x, y = (int(v) for v in value.split(","))
            wire.send(mouse, 1, struct.pack("=IIIII", now_ms(), x, y, width, height))
            wire.send(mouse, 4)
        elif kind in BUTTONS:
            for state in (1, 0):
                wire.send(mouse, 2, struct.pack("=III", now_ms(), BUTTONS[kind], state))
                wire.send(mouse, 4)
                wire.sync()
                time.sleep(0.08)
        elif kind == "wheel":
            notches = int(value)
            for _ in range(abs(notches)):
                sign = 1 if notches > 0 else -1
                wire.send(mouse, 5, struct.pack("=I", 0))
                wire.send(mouse, 7, struct.pack("=II", now_ms(), 0) + fixed(15 * sign) + struct.pack("=i", sign))
                wire.send(mouse, 4)
                wire.sync()
                time.sleep(0.05)
        elif kind == "wait":
            time.sleep(int(value) / 1000)
        else:
            sys.exit(f"no step {step}")
        wire.sync()
        time.sleep(0.15)


if __name__ == "__main__":
    main()
