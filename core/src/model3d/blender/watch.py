# Run by Blender before the file is read, on systems that do not end a child with its parent: a Blender
# whose Lanterna is gone ends too. It cannot run while Blender is inside one long call of its own.
import os
import sys
import threading


def watch_parent():
    pid = int(os.environ.get("LANTERNA_PARENT_PID", "0") or 0)
    if pid <= 0 or sys.platform == "win32":
        return

    def loop():
        import time

        while True:
            time.sleep(1.0)
            try:
                os.kill(pid, 0)
            except OSError:
                os._exit(5)

    threading.Thread(target=loop, daemon=True).start()


try:
    watch_parent()
except BaseException:
    pass
