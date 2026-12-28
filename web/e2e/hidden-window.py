"""A program that takes a window back in the instant it shows it, as Innovus does with "Overlay"."""
import ctypes
import os
import sys
import time

x11 = ctypes.CDLL("libX11.so.6")
x11.XOpenDisplay.restype = ctypes.c_void_p
here = ctypes.c_void_p(x11.XOpenDisplay(None))
Window = ctypes.c_ulong
x11.XDefaultRootWindow.restype = x11.XCreateSimpleWindow.restype = Window
root = Window(x11.XDefaultRootWindow(here))


def window(name):
    made = Window(x11.XCreateSimpleWindow(here, root, 20, 20, 300, 200, 0, ctypes.c_ulong(0), ctypes.c_ulong(0)))
    x11.XStoreName(here, made, name)
    return made


taken, again, stays = window(b"taken"), window(b"again"), window(b"stays")
x11.XMapWindow(here, taken)
x11.XWithdrawWindow(here, taken, 0)
x11.XMapWindow(here, again)
x11.XWithdrawWindow(here, again, 0)
x11.XMapWindow(here, again)
x11.XMapWindow(here, stays)
x11.XSync(here, 0)
while not os.path.exists(sys.argv[1]):
    time.sleep(0.1)
x11.XMapWindow(here, taken)
x11.XSync(here, 0)
time.sleep(600)
