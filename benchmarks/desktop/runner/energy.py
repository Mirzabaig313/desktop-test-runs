"""What the whole Mac draws at this moment, from its own power sensor. Everyone may read it.

An app also makes the graphics chip, the memory, the screen and the window server work. Only the
power of the whole machine has all of that in it, and it is what empties a battery.
"""

import ctypes
import functools

from gpu import io, pointer

# The system's total power, in watts. The sensor has a new value about once a second.
TOTAL_POWER = b"PSTR"
FLOAT = b"flt "
ASK, READ_VALUE, READ_INFO = 2, 5, 9


class Info(ctypes.Structure):
    _fields_ = [("size", ctypes.c_uint32), ("type", ctypes.c_uint32), ("flags", ctypes.c_uint8)]


class Message(ctypes.Structure):
    """What the driver of the sensors takes and gives. It has no public header."""

    _fields_ = [
        ("key", ctypes.c_uint32),
        ("version", ctypes.c_uint8 * 6),
        ("limits", ctypes.c_uint32 * 4),
        ("info", Info),
        ("result", ctypes.c_uint8),
        ("status", ctypes.c_uint8),
        ("command", ctypes.c_uint8),
        ("index", ctypes.c_uint32),
        ("value", ctypes.c_uint8 * 32),
    ]


io.IOServiceGetMatchingService.argtypes = [ctypes.c_uint32, pointer]
io.IOServiceGetMatchingService.restype = ctypes.c_uint32
io.IOServiceOpen.argtypes = [ctypes.c_uint32, ctypes.c_uint32, ctypes.c_uint32, pointer]
io.IOConnectCallStructMethod.argtypes = [
    ctypes.c_uint32, ctypes.c_uint32, pointer, ctypes.c_size_t, pointer, pointer
]


def _ask(sensors, question):
    answer, size = Message(), ctypes.c_size_t(ctypes.sizeof(Message))
    code = io.IOConnectCallStructMethod(
        sensors, ASK, ctypes.byref(question), size.value, ctypes.byref(answer), ctypes.byref(size)
    )
    return answer if code == 0 and answer.result == 0 else None


@functools.lru_cache(maxsize=None)
def _sensor():
    """(the open driver, the question for the total power), or None. A virtual Mac has no sensor."""
    service = io.IOServiceGetMatchingService(0, io.IOServiceMatching(b"AppleSMC"))
    if not service:
        return None
    sensors = ctypes.c_uint32()
    myself = ctypes.c_uint32.in_dll(ctypes.CDLL(None), "mach_task_self_")
    code = io.IOServiceOpen(service, myself, 0, ctypes.byref(sensors))
    io.IOObjectRelease(service)
    question = Message(key=int.from_bytes(TOTAL_POWER, "big"), command=READ_INFO)
    about = _ask(sensors, question) if code == 0 else None
    if not about or about.info.type != int.from_bytes(FLOAT, "big"):
        return None
    question.info, question.command = about.info, READ_VALUE
    return sensors, question


def watts():
    """The power of the whole Mac, or None when it does not say."""
    sensor = _sensor()
    answer = _ask(*sensor) if sensor else None
    return ctypes.c_float.from_buffer_copy(answer.value).value if answer else None
