# Run by Blender in background mode on a .blend file: writes the scene, with its modifiers applied, as a
# GLB file. The path of the output is the last argument. Nothing here reads the file as code.
import os
import sys
import threading

CANNOT_EXPORT = 4
FAILED = 5


def quit_with(code):
    sys.stdout.flush()
    sys.stderr.flush()
    os._exit(code)


def watch_parent():
    # Where the system does not end a child with its parent, a Blender whose Lanterna died goes too.
    pid = int(os.environ.get("LANTERNA_PARENT_PID", "0") or 0)
    if pid <= 0 or sys.platform == "win32":
        return

    def loop():
        import time

        while True:
            time.sleep(2.0)
            try:
                os.kill(pid, 0)
            except OSError:
                os._exit(FAILED)

    threading.Thread(target=loop, daemon=True).start()


def exporter_options(bpy):
    try:
        return bpy.ops.export_scene.gltf.get_rna_type().properties
    except Exception:
        return None


def main():
    import bpy

    watch_parent()
    out = sys.argv[-1]
    if bpy.app.version < (2, 80, 0):
        quit_with(CANNOT_EXPORT)
    known = exporter_options(bpy)
    if known is None:
        try:
            import addon_utils

            addon_utils.enable("io_scene_gltf2", default_set=False)
        except Exception:
            pass
        known = exporter_options(bpy)
    if known is None:
        quit_with(CANNOT_EXPORT)
    wanted = {
        "export_format": "GLB",
        "export_apply": True,
        "export_animations": False,
        "export_cameras": False,
        "export_lights": False,
        "export_yup": True,
        "use_visible": True,
        "export_extras": False,
    }
    # Only the options this version of the exporter knows are given: a name it lacks is an error.
    options = {name: value for name, value in wanted.items() if name in known}
    result = bpy.ops.export_scene.gltf(filepath=out, **options)
    if "FINISHED" not in result:
        quit_with(FAILED)
    quit_with(0)


try:
    main()
except SystemExit:
    raise
except BaseException as error:
    print("lanterna: " + repr(error), file=sys.stderr)
    quit_with(FAILED)
