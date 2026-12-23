# Run by Blender in background mode on a .blend file: writes the scene, with its modifiers applied, as a
# GLB file. The path of the output is the last argument. Nothing here reads the file as code.
import os
import sys

CANNOT_EXPORT = 4
FAILED = 5


def quit_with(code):
    sys.stdout.flush()
    sys.stderr.flush()
    os._exit(code)


def exporter_options(bpy):
    try:
        return bpy.ops.export_scene.gltf.get_rna_type().properties
    except Exception:
        return None


def main():
    import bpy

    out = sys.argv[-1]
    try:
        # No network, whatever the version does by default (the setting does not exist in the oldest ones).
        bpy.context.preferences.system.use_online_access = False
    except Exception:
        pass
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
