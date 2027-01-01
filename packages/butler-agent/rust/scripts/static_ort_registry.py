"""Registry of every native target.

static_ort_build.py and static_ort_targets.py are part of every published
SDK's key, so a target added later is defined in its own file and leaves the
published keys unchanged. recipe_file adds that file to the target's own key,
and build_as names the shared build recipe it runs.
"""
import static_ort_targets
import static_ort_windows_arm64

TARGETS = {**static_ort_targets.TARGETS, "windows-arm64": static_ort_windows_arm64.DEFINITION}
