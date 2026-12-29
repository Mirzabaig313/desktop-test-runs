"""The Mac's own counters, and a way to start an app so that all its processes can be found.

Nothing here knows an app. Python 3 of the Mac's developer tools is enough.
"""

import ctypes
import errno
import os
import signal
import subprocess

lib = ctypes.CDLL("/usr/lib/libSystem.B.dylib", use_errno=True)

RUSAGE_INFO_V6 = 6
PROC_PIDT_SHORTBSDINFO = 13
HOST_CPU_LOAD_INFO = 3
SPAWN_SETPGROUP, SPAWN_SETSIGDEF, SPAWN_CLOEXEC_DEFAULT = 0x2, 0x4, 0x4000


def fields(names, kind):
    return [(name, kind) for name in names.split()]


class RusageInfo(ctypes.Structure):
    """rusage_info_v6 of <sys/resource.h>."""

    _fields_ = [("uuid", ctypes.c_uint8 * 16)] + fields(
        "user_time system_time pkg_idle_wkups interrupt_wkups pageins wired_size resident_size "
        "phys_footprint start_abstime exit_abstime child_user_time child_system_time "
        "child_pkg_idle_wkups child_interrupt_wkups child_pageins child_elapsed_abstime "
        "diskio_bytesread diskio_byteswritten qos_default qos_maintenance qos_background "
        "qos_utility qos_legacy qos_user_initiated qos_user_interactive billed_system_time "
        "serviced_system_time logical_writes lifetime_max_phys_footprint instructions cycles "
        "billed_energy serviced_energy interval_max_phys_footprint runnable_time flags user_ptime "
        "system_ptime pinstructions pcycles energy_nj penergy_nj",
        ctypes.c_uint64,
    ) + [("rest", ctypes.c_uint64 * 14)]


class ShortInfo(ctypes.Structure):
    """proc_bsdshortinfo of <sys/proc_info.h>."""

    _fields_ = (
        fields("pid ppid pgid status", ctypes.c_uint32)
        + [("comm", ctypes.c_char * 16)]
        + fields("flags uid gid ruid rgid svuid svgid reserved", ctypes.c_uint32)
    )


class Timebase(ctypes.Structure):
    _fields_ = fields("numer denom", ctypes.c_uint32)


_timebase = Timebase()
lib.mach_timebase_info(ctypes.byref(_timebase))
# proc_pid_rusage counts processor time in ticks of the Mach clock.
SECONDS_PER_TICK = _timebase.numer / _timebase.denom / 1e9


class Usage:
    """What one process has used so far."""

    def __init__(self, info):
        self.start = info.start_abstime
        self.cpu_s = (info.user_time + info.system_time) * SECONDS_PER_TICK
        self.energy_j = info.energy_nj / 1e9
        self.footprint = info.phys_footprint
        self.peak = info.lifetime_max_phys_footprint


def usage(pid):
    """None when the process is gone. Raises when the system refuses to answer."""
    info = RusageInfo()
    if lib.proc_pid_rusage(pid, RUSAGE_INFO_V6, ctypes.byref(info)) == 0:
        return Usage(info)
    code = ctypes.get_errno()
    if code == errno.ESRCH:
        return None
    raise OSError(code, f"no counters of process {pid}: {os.strerror(code)}")


def _all_pids():
    room = lib.proc_listallpids(None, 0) + 64
    pids = (ctypes.c_int * room)()
    count = lib.proc_listallpids(pids, ctypes.sizeof(pids))
    return [pid for pid in pids[:count] if pid > 0]


def processes_of(root):
    """The app's processes: `root`, their children, and the helpers that the system started for
    them. A web view's helpers are children of launchd, but the system notes who answers for them.
    """
    parents = {}
    info = ShortInfo()
    for pid in _all_pids():
        size = ctypes.sizeof(info)
        if lib.proc_pidinfo(pid, PROC_PIDT_SHORTBSDINFO, 0, ctypes.byref(info), size) == size:
            parents[pid] = {info.ppid, lib.responsibility_get_pid_responsible_for_pid(pid)}
    found, grown = {root}, True
    while grown:
        more = {pid for pid, over in parents.items() if pid not in found and over & found}
        found |= more
        grown = bool(more)
    return found


def machine_cpu_s():
    """The processor time that the whole machine has used, over all its cores."""
    ticks, count = (ctypes.c_uint32 * 4)(), ctypes.c_uint32(4)
    if lib.host_statistics(lib.mach_host_self(), HOST_CPU_LOAD_INFO, ticks, ctypes.byref(count)):
        raise OSError("the machine's processor time cannot be read")
    user, system, _idle, nice = ticks
    return (user + system + nice) / os.sysconf("SC_CLK_TCK")


class Serial(ctypes.Structure):
    """ProcessSerialNumber, by which the system's list of apps knows a program."""

    _fields_ = fields("high low", ctypes.c_uint32)


services = ctypes.CDLL(
    "/System/Library/Frameworks/ApplicationServices.framework/ApplicationServices"
)


def to_front(pid):
    """Makes a program with a window the active one, as a click on it would."""
    serial = Serial()
    if services.GetProcessForPID(pid, ctypes.byref(serial)) == 0:
        services.SetFrontProcess(ctypes.byref(serial))


def front():
    """The process of the active app. While the screen is locked it is the lock's."""
    serial, pid = Serial(), ctypes.c_int(-1)
    if services.GetFrontProcess(ctypes.byref(serial)) == 0:
        services.GetProcessPID(ctypes.byref(serial), ctypes.byref(pid))
    return pid.value


def _ps(*words):
    return subprocess.run(["/bin/ps", *words], capture_output=True, text=True).stdout


def window_server():
    """The process that puts all windows on the screen, or None."""
    for line in _ps("-axo", "pid=,comm=").splitlines():
        pid, name = line.split(None, 1)
        if name.endswith("/WindowServer"):
            return int(pid)
    return None


def seconds_of(clock):
    """`ps` writes processor time as 1:02.34 or 1:02:03.45."""
    seconds = 0.0
    for part in clock.strip().split(":"):
        seconds = seconds * 60 + float(part or 0)
    return seconds


def cpu_of_another_user(pid):
    """Processor time in seconds, to a hundredth. `proc_pid_rusage` tells only of our own."""
    return seconds_of(_ps("-o", "time=", "-p", str(pid)))


def screen_problems(width, height):
    """Why a window of this size, in points, would not be seen. Apps draw less for a hidden one."""
    graphics = ctypes.CDLL("/System/Library/Frameworks/CoreGraphics.framework/CoreGraphics")
    core = ctypes.CDLL("/System/Library/Frameworks/CoreFoundation.framework/CoreFoundation")
    graphics.CGSessionCopyCurrentDictionary.restype = ctypes.c_void_p
    graphics.CGDisplayPixelsWide.restype = graphics.CGDisplayPixelsHigh.restype = ctypes.c_size_t
    core.CFStringCreateWithCString.restype = ctypes.c_void_p
    core.CFStringCreateWithCString.argtypes = [ctypes.c_void_p, ctypes.c_char_p, ctypes.c_uint32]
    core.CFDictionaryContainsKey.argtypes = [ctypes.c_void_p, ctypes.c_void_p]
    session = graphics.CGSessionCopyCurrentDictionary()
    if not session:
        return ["nobody is logged in at the screen"]
    problems = []
    utf8 = 0x08000100
    # The key is there only while the screen is locked.
    locked = core.CFStringCreateWithCString(None, b"CGSSessionScreenIsLocked", utf8)
    if core.CFDictionaryContainsKey(session, locked):
        problems.append("the screen is locked")
    display = graphics.CGMainDisplayID()
    wide, high = graphics.CGDisplayPixelsWide(display), graphics.CGDisplayPixelsHigh(display)
    if not wide:
        return [*problems, "the system reports no screen"]
    if graphics.CGDisplayIsAsleep(display):
        problems.append("the screen is asleep")
    if wide < width or high < height:
        problems.append(f"the screen has {wide} x {high} points, and the window {width} x {height}")
    return problems


def _checked(code):
    if code != 0:
        raise OSError(code, os.strerror(code))


def start(program, arguments, folder, output, errors):
    """Starts a program with its standard output and error on two open files, and returns its id.

    The new process answers for itself. Otherwise its helpers would count as the terminal's, and
    `processes_of` could not tell whose they are.
    """
    attributes, actions = ctypes.c_void_p(), ctypes.c_void_p()
    _checked(lib.posix_spawnattr_init(ctypes.byref(attributes)))
    _checked(lib.posix_spawn_file_actions_init(ctypes.byref(actions)))
    try:
        # Python ignores SIGPIPE, and a program would inherit that.
        defaults = ctypes.c_uint32(1 << (signal.SIGPIPE - 1))
        _checked(lib.posix_spawnattr_setsigdefault(ctypes.byref(attributes), ctypes.byref(defaults)))
        _checked(lib.posix_spawnattr_setpgroup(ctypes.byref(attributes), 0))
        flags = SPAWN_SETPGROUP | SPAWN_SETSIGDEF | SPAWN_CLOEXEC_DEFAULT
        _checked(lib.posix_spawnattr_setflags(ctypes.byref(attributes), ctypes.c_short(flags)))
        _checked(lib.responsibility_spawnattrs_setdisclaim(ctypes.byref(attributes), 1))
        to = ctypes.byref(actions)
        _checked(lib.posix_spawn_file_actions_addopen(to, 0, b"/dev/null", os.O_RDONLY, 0))
        _checked(lib.posix_spawn_file_actions_adddup2(to, output, 1))
        _checked(lib.posix_spawn_file_actions_adddup2(to, errors, 2))
        _checked(lib.posix_spawn_file_actions_addchdir_np(to, os.fsencode(folder)))
        words = [os.fsencode(word) for word in [program, *arguments]]
        variables = [os.fsencode(f"{name}={value}") for name, value in os.environ.items()]
        pid = ctypes.c_int()
        _checked(
            lib.posix_spawn(
                ctypes.byref(pid),
                words[0],
                to,
                ctypes.byref(attributes),
                (ctypes.c_char_p * (len(words) + 1))(*words, None),
                (ctypes.c_char_p * (len(variables) + 1))(*variables, None),
            )
        )
        return pid.value
    finally:
        lib.posix_spawnattr_destroy(ctypes.byref(attributes))
        lib.posix_spawn_file_actions_destroy(ctypes.byref(actions))
