"""Emit a genuine unmodified F-key on a private synthetic Xvfb desktop.

xdotool can select a modified level even when Xvfb repeats function keys at several
levels. Select only a base-level keysym and assert no command modifiers are
held. This is test-only output, never a hook or observation of user input.
"""
import ctypes as c
import os
import sys
import time


def base_keycode(symbols, first, width, wanted):
    for offset in range(0, len(symbols), width):
        if symbols[offset] == wanted:
            return first + offset // width
    raise RuntimeError("Function key has no unmodified base-level mapping")


def press_function_key(name):
    if sys.platform != "linux" or os.environ.get("GITHUB_ACTIONS") != "true":
        raise RuntimeError("Only ephemeral synthetic Linux validation is allowed")
    if not os.environ.get("DISPLAY") or os.environ["DISPLAY"] in (":0", ":0.0"):
        raise RuntimeError("A private Xvfb display is required")
    if name not in {"F2", "F3", "F4", "F5", "F6", "F7"}:
        raise ValueError("Only the fixture's retired-shortcut function keys are supported")
    x = c.CDLL("libX11.so.6")
    xt = c.CDLL("libXtst.so.6")
    x.XOpenDisplay.argtypes = [c.c_char_p]
    x.XOpenDisplay.restype = c.c_void_p
    x.XDefaultRootWindow.argtypes = [c.c_void_p]
    x.XDefaultRootWindow.restype = c.c_ulong
    x.XDisplayKeycodes.argtypes = [c.c_void_p, c.POINTER(c.c_int), c.POINTER(c.c_int)]
    x.XGetKeyboardMapping.argtypes = [c.c_void_p, c.c_ubyte, c.c_int, c.POINTER(c.c_int)]
    x.XGetKeyboardMapping.restype = c.POINTER(c.c_ulong)
    x.XStringToKeysym.argtypes = [c.c_char_p]
    x.XStringToKeysym.restype = c.c_ulong
    x.XQueryPointer.argtypes = [c.c_void_p, c.c_ulong, c.POINTER(c.c_ulong), c.POINTER(c.c_ulong),
                              c.POINTER(c.c_int), c.POINTER(c.c_int), c.POINTER(c.c_int), c.POINTER(c.c_int), c.POINTER(c.c_uint)]
    x.XFree.argtypes = [c.c_void_p]
    x.XSync.argtypes = [c.c_void_p, c.c_int]
    x.XCloseDisplay.argtypes = [c.c_void_p]
    xt.XTestFakeKeyEvent.argtypes = [c.c_void_p, c.c_uint, c.c_int, c.c_ulong]
    display = x.XOpenDisplay(None)
    if not display:
        raise RuntimeError("Cannot open private Xvfb display")
    try:
        root, child = c.c_ulong(), c.c_ulong()
        coords = [c.c_int() for _ in range(4)]
        mask = c.c_uint()
        if not x.XQueryPointer(display, x.XDefaultRootWindow(display), c.byref(root), c.byref(child),
                               *(c.byref(v) for v in coords), c.byref(mask)):
            raise RuntimeError("Cannot verify the fixture's modifier state")
        if mask.value & (1 | 4 | 8 | 64):  # Shift, Control, Alt, Super; ignore Num/Caps Lock.
            raise RuntimeError(f"Synthetic fixture left command modifiers held: {mask.value:#x}")
        low, high, width = c.c_int(), c.c_int(), c.c_int()
        x.XDisplayKeycodes(display, c.byref(low), c.byref(high))
        count = high.value - low.value + 1
        mapping = x.XGetKeyboardMapping(display, low.value, count, c.byref(width))
        if not mapping or width.value < 1:
            raise RuntimeError("Cannot read the private server's keymap")
        try:
            code = base_keycode(mapping[:count * width.value], low.value, width.value, x.XStringToKeysym(name.encode()))
        finally:
            x.XFree(mapping)
        if not xt.XTestFakeKeyEvent(display, code, 1, 0):
            raise RuntimeError("Synthetic function-key press failed")
        try:
            x.XSync(display, 0)
            time.sleep(0.02)
        finally:
            if not xt.XTestFakeKeyEvent(display, code, 0, 0):
                raise RuntimeError("Synthetic function-key release failed")
            x.XSync(display, 0)
    finally:
        x.XCloseDisplay(display)


if __name__ == "__main__":
    press_function_key(sys.argv[1])
