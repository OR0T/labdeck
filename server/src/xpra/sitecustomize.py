# labdeck starts xpra with this file on its PYTHONPATH; Python reads it before xpra.
#
# A program may ask for two sizes before its window is shown, as xterm does: one letter, then 80x24.
# xpra answers each request twice, with the change itself and with a notice of its own. The notice
# of the first can come after the second request. The program takes it for the answer, writes one
# letter down as its size, and xpra opens the window with that. So the notice is sent only when
# nothing changed, as ICCCM 4.1.5 has it. An xpra whose insides differ is left as it is.

import importlib.util
import os
import sys

NAME = "xpra.x11.gtk.wm"


class Answers:
    """The module's X11Window, which it configures windows with that are not shown yet."""

    def __init__(self, real):
        self.real = real
        self.changed = False

    def __getattr__(self, name):
        return getattr(self.real, name)

    def configure(self, xid, *asked):
        before = self.real.getGeometry(xid)
        self.real.configure(xid, *asked)
        self.changed = self.real.getGeometry(xid) != before

    def sendConfigureNotify(self, xid):
        if not self.changed:
            self.real.sendConfigureNotify(xid)


class Finder:
    def find_spec(self, name, path=None, target=None):
        if name != NAME:
            return None
        sys.meta_path.remove(self)
        spec = importlib.util.find_spec(name)
        if spec and spec.loader:
            load = spec.loader.exec_module

            def exec_module(module):
                load(module)
                real = getattr(module, "X11Window", None)
                if all(hasattr(real, used) for used in ("getGeometry", "configure", "sendConfigureNotify")):
                    module.X11Window = Answers(real)

            spec.loader.exec_module = exec_module
        return spec


sys.meta_path.insert(0, Finder())

# What xpra starts does not need this, and a sitecustomize that this one hides has its turn.
here = os.path.dirname(os.path.abspath(__file__))
sys.path[:] = [path for path in sys.path if os.path.abspath(path) != here]
kept = [path for path in os.environ.get("PYTHONPATH", "").split(os.pathsep) if path and os.path.abspath(path) != here]
if kept:
    os.environ["PYTHONPATH"] = os.pathsep.join(kept)
else:
    os.environ.pop("PYTHONPATH", None)
this = sys.modules.pop("sitecustomize")
try:
    import sitecustomize  # noqa: F401
except ImportError:
    sys.modules["sitecustomize"] = this
