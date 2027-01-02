"""Windows ARM64: the Windows recipe on an ARM64 host. The architecture comes from the developer environment."""
from static_ort_targets import TARGETS

DEFINITION = {
    **TARGETS["windows-x64"],
    "host": ("win32", ("ARM64",)),
    "build_as": "windows-x64",
    "recipe_file": "static_ort_windows_arm64.py",
}
