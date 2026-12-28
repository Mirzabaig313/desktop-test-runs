"""What each process gives the graphics chip to do, from the system's registry of drivers.

`ioreg` shows the same numbers to everyone: for each program that uses the chip, when it last handed
over work and how much of the chip's time it has used. A frame needs at least one hand-over, so the
moments at which that time changes count the frames of any app, whatever it is built with.
"""

import ctypes
import re
import threading
import time

io = ctypes.CDLL("/System/Library/Frameworks/IOKit.framework/IOKit")
core = ctypes.CDLL("/System/Library/Frameworks/CoreFoundation.framework/CoreFoundation")
pointer = ctypes.c_void_p

POLL_EVERY_S = 0.003
# Several hand-overs this close together are one frame. A screen with 120 Hz has one every 8.3 ms.
ONE_FRAME_S = 0.005
UTF8, SINT64 = 0x08000100, 4


def _declare(library, result, *names_and_arguments):
    for name, *arguments in names_and_arguments:
        function = getattr(library, name)
        function.restype, function.argtypes = result, arguments


_declare(core, pointer, ("CFStringCreateWithCString", pointer, ctypes.c_char_p, ctypes.c_uint32),
         ("CFDictionaryGetValue", pointer, pointer),
         ("CFArrayGetValueAtIndex", pointer, ctypes.c_long))
_declare(core, ctypes.c_long, ("CFArrayGetCount", pointer))
_declare(core, ctypes.c_ubyte, ("CFNumberGetValue", pointer, ctypes.c_long, pointer),
         ("CFStringGetCString", pointer, ctypes.c_char_p, ctypes.c_long, ctypes.c_uint32))
_declare(core, None, ("CFRelease", pointer))
_declare(io, pointer, ("IOServiceMatching", ctypes.c_char_p),
         ("IORegistryEntryCreateCFProperty", ctypes.c_uint32, pointer, pointer, ctypes.c_uint32))
_declare(io, ctypes.c_uint32, ("IOIteratorNext", ctypes.c_uint32))
_declare(io, ctypes.c_int,
         ("IOServiceGetMatchingServices", ctypes.c_uint32, pointer, pointer),
         ("IORegistryEntryGetChildIterator", ctypes.c_uint32, ctypes.c_char_p, pointer),
         ("IORegistryEntryGetRegistryEntryID", ctypes.c_uint32, pointer),
         ("IOObjectRelease", ctypes.c_uint32))


def _text(words):
    return core.CFStringCreateWithCString(None, words.encode(), UTF8)


CREATOR, USAGE = _text("IOUserClientCreator"), _text("AppUsage")
LAST, TIME = _text("lastSubmittedTime"), _text("accumulatedGPUTime")


def _each(iterator):
    while entry := io.IOIteratorNext(iterator):
        yield entry
    io.IOObjectRelease(iterator)


def _number(dictionary, key):
    value, found = ctypes.c_int64(), core.CFDictionaryGetValue(dictionary, key)
    if found:
        core.CFNumberGetValue(found, SINT64, ctypes.byref(value))
    return value.value


def _pid(client):
    """The process that opened this client of the driver. The registry says `pid 123, name`."""
    creator = io.IORegistryEntryCreateCFProperty(client, CREATOR, None, 0)
    if not creator:
        return None
    text = ctypes.create_string_buffer(256)
    core.CFStringGetCString(creator, text, len(text), UTF8)
    core.CFRelease(creator)
    found = re.match(rb"pid (\d+),", text.value)
    return int(found[1]) if found else None


def _usage(client):
    """(the last hand-overs, the chip's time in nanoseconds) of one client."""
    usage = io.IORegistryEntryCreateCFProperty(client, USAGE, None, 0)
    if not usage:
        return (), 0
    queues = [core.CFArrayGetValueAtIndex(usage, i) for i in range(core.CFArrayGetCount(usage))]
    result = tuple(_number(q, LAST) for q in queues), sum(_number(q, TIME) for q in queues)
    core.CFRelease(usage)
    return result


def _clients():
    """(id, process, client) of everything that uses the chip. The caller releases the clients."""
    chips, clients = ctypes.c_uint32(), ctypes.c_uint32()
    if io.IOServiceGetMatchingServices(0, io.IOServiceMatching(b"IOAccelerator"), ctypes.byref(chips)):
        return
    for chip in _each(chips):
        if io.IORegistryEntryGetChildIterator(chip, b"IOService", ctypes.byref(clients)) == 0:
            for client in _each(clients):
                number = ctypes.c_uint64()
                io.IORegistryEntryGetRegistryEntryID(client, ctypes.byref(number))
                yield number.value, _pid(client), client
        io.IOObjectRelease(chip)


class _Group:
    """The processes whose work counts together."""

    def __init__(self):
        self.clients, self.last, self.first_time, self.time = {}, {}, {}, {}
        self.frames, self.counted_at = 0, 0.0

    def read(self, now):
        is_new = False
        for number, client in self.clients.items():
            last, self.time[number] = _usage(client)
            is_new |= self.last.get(number, last) != last
            self.last[number] = last
            self.first_time.setdefault(number, self.time[number])
        if is_new and now - self.counted_at >= ONE_FRAME_S:
            self.frames, self.counted_at = self.frames + 1, now

    def seconds(self):
        return sum(self.time[number] - self.first_time[number] for number in self.time) / 1e9


class FrameCount:
    """Counts the frames of an app and of the window server between `start` and `stop`."""

    def __init__(self, server):
        self.server = server
        self.app, self.screen = _Group(), _Group()
        self.lock, self.ended = threading.Lock(), threading.Event()
        self.thread = threading.Thread(target=self._poll, daemon=True)

    def start(self, processes):
        self.look_for(processes)
        self.thread.start()

    def look_for(self, processes):
        """Takes in what `processes` have opened since. Work before that does not count."""
        with self.lock:
            for number, pid, client in _clients():
                group = self.app if pid in processes else self.screen if pid == self.server else None
                if group and number not in group.clients:
                    group.clients[number] = client
                else:
                    io.IOObjectRelease(client)

    def _poll(self):
        while not self.ended.is_set():
            with self.lock:
                now = time.monotonic()
                self.app.read(now)
                self.screen.read(now)
            time.sleep(POLL_EVERY_S)

    def stop(self):
        if self.ended.is_set():
            return
        self.ended.set()
        if self.thread.ident:
            self.thread.join()
        for group in (self.app, self.screen):
            for client in group.clients.values():
                io.IOObjectRelease(client)
            group.clients = {}
