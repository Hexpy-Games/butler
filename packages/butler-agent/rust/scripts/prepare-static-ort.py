#!/usr/bin/env python3
"""Prepare the pinned static ONNX Runtime link cache, protoc and CMake for one native target."""

import argparse
import hashlib
import glob
import json
import os
import pathlib
import platform
import re
import shutil
import subprocess
import sys
import tarfile
import uuid
import zipfile

from static_ort_build import check_space, run_build
import static_ort_host as host
import static_ort_prebuilt as prebuilt


SCRIPT = pathlib.Path(__file__).resolve()
RUST_ROOT = SCRIPT.parent.parent
LOCK = SCRIPT.with_name("static-ort.lock.json")
EXPECTED_ORT_LIBS = (
    "common", "flatbuffers", "framework", "graph", "lora", "mlas",
    "optimizer", "providers", "session", "util",
)
MIN_FREE_BYTES = 8 * 1024**3
MAX_DOWNLOAD_SECONDS = 20 * 60
MAX_ARCHIVE_BYTES = 512 * 1024**2

from static_ort_registry import TARGETS
from static_ort_host import command, fail, sha256


def archive_names(target):
    return {
        "onnxruntime": "onnxruntime.tar.gz", "onnx": "onnx.tar.gz",
        "eigen": "eigen.zip", "cmake": TARGETS[target]["cmake_archive"],
        "ninja": "ninja.zip", "protoc": "protoc.zip",
    }


def host_target():
    for name, spec in TARGETS.items():
        system, machines = spec["host"]
        if sys.platform == system and platform.machine() in machines:
            return name
    fail("Static ONNX Runtime preparation supports only macOS arm64, Linux x64/arm64 "
         "and Windows x64/arm64 hosts.")


def target_lock(lock, target):
    """The lock inputs of one target: shared sources plus that target's tools and build."""
    if lock.get("schema") != "butler.static-ort.v2":
        fail("Static ORT lock schema changed unexpectedly")
    entry = lock["targets"].get(target)
    if entry is None:
        fail(f"Static ORT lock has no target {target}")
    if set(lock["sources"]) & set(entry["tools"]):
        fail("Static ORT lock tool names collide with source names")
    return {
        "schema": lock["schema"],
        "target": target,
        "rust_target": entry["rust_target"],
        "ort_api": lock["ort_api"],
        "ort_sys": lock["ort_sys"],
        "sources": {**lock["sources"], **entry["tools"]},
        "build": entry["build"],
    }


def root_for_target():
    selected = os.environ.get("CARGO_TARGET_DIR")
    target = pathlib.Path(selected) if selected else RUST_ROOT / "target"
    if not target.is_absolute():
        target = RUST_ROOT / target
    return target.resolve() / "native-deps"


def lock_exclusive(stream):
    """A non-blocking exclusive lock held until the process exits."""
    if os.name == "nt":
        import msvcrt
        busy = OSError
    else:
        import fcntl
        busy = BlockingIOError
    try:
        if os.name == "nt":
            msvcrt.locking(stream.fileno(), msvcrt.LK_NBLCK, 1)
        else:
            fcntl.flock(stream, fcntl.LOCK_EX | fcntl.LOCK_NB)
    except busy:
        fail("Another process is preparing the same static ORT cache; retry after it finishes")


def download(spec, destination, target):
    if destination.is_file() and sha256(destination) == spec["sha256"]:
        return
    if destination.exists():
        fail(f"Unverified download already exists: {destination}")
    if shutil.disk_usage(destination.parent).free <= MIN_FREE_BYTES + MAX_ARCHIVE_BYTES:
        fail("Insufficient free space to download pinned build source")
    temporary = destination.with_name(destination.name + ".part")
    try:
        curl = pathlib.Path(TARGETS[target]["curl"])
        if not curl.is_file():
            fail(f"System curl ({curl}) is required for pinned archive download")
        subprocess.run([
            str(curl), "--fail", "--location", "--silent", "--show-error",
            "--connect-timeout", "30", "--max-time", str(MAX_DOWNLOAD_SECONDS),
            "--max-filesize", str(MAX_ARCHIVE_BYTES),
            "--retry", "5", "--retry-all-errors", "--retry-delay", "10",
            "--output", str(temporary), spec["url"],
        ], check=True, timeout=MAX_DOWNLOAD_SECONDS + 30)
        if sha256(temporary) != spec["sha256"]:
            fail(f"Archive digest mismatch: {spec['url']}")
        temporary.rename(destination)
    finally:
        temporary.unlink(missing_ok=True)


def archive_members_safe(names):
    for name in names:
        parts = pathlib.PurePosixPath(name).parts
        if name.startswith("/") or ".." in parts:
            fail(f"Unsafe archive member: {name}")


def native_path(path):
    """The path for bulk file operations: on Windows its extended-length form,
    because archive members (ONNX test data) nest past MAX_PATH."""
    if os.name != "nt":
        return path
    return pathlib.Path("\\\\?\\" + str(path.resolve()))


def stage_name(kind, fingerprint):
    """A unique staging directory name; short on Windows to keep build paths under MAX_PATH."""
    if os.name == "nt":
        return f".{kind[0]}{uuid.uuid4().hex[:8]}.tmp"
    return f".{kind}{fingerprint}.{os.getpid()}.{uuid.uuid4().hex}.tmp"


def extract(archive, destination):
    destination.mkdir(parents=True)
    if archive.suffix == ".zip":
        with zipfile.ZipFile(archive) as source:
            members = source.infolist()
            archive_members_safe(item.filename for item in members)
            expanded = sum(item.file_size for item in members)
            if expanded > 4 * 1024**3 or shutil.disk_usage(destination).free <= MIN_FREE_BYTES + expanded:
                fail("Archive expansion exceeds disk resource bound")
            for item in members:
                if (item.external_attr >> 16) & 0o170000 == 0o120000:
                    fail(f"Unexpected archive symlink: {item.filename}")
            source.extractall(native_path(destination))
    else:
        with tarfile.open(archive, "r:gz") as source:
            members = source.getmembers()
            archive_members_safe(item.name for item in members)
            expanded = sum(item.size for item in members)
            if expanded > 4 * 1024**3 or shutil.disk_usage(destination).free <= MIN_FREE_BYTES + expanded:
                fail("Archive expansion exceeds disk resource bound")
            for item in members:
                if item.issym() or item.islnk():
                    target = (destination / item.name).parent / item.linkname
                    if not target.resolve().is_relative_to(destination.resolve()):
                        fail(f"Archive link escapes extraction root: {item.name}")
            source.extractall(native_path(destination))


def sole_directory(root):
    children = list(root.iterdir())
    if len(children) != 1 or not children[0].is_dir():
        fail(f"Expected one archive source directory under {root}")
    return children[0]


def release_env_preflight(env):
    """Vendored Rust dependencies must not be redirected to host packages."""
    for name in ("LIBSQLITE3_SYS_USE_PKG_CONFIG", "ZSTD_SYS_USE_PKG_CONFIG",
                 "RUSTONIG_SYSTEM_LIBONIG", "RUSTONIG_DYNAMIC_LIBONIG", "LIBRARY_PATH", "PKG_CONFIG_PATH"):
        if env.get(name) or (name == "ZSTD_SYS_USE_PKG_CONFIG" and name in env):
            fail(f"Release environment rejects {name}: redirects vendored native dependencies")
    for name, value in env.items():
        if name in ("RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS", "CARGO_BUILD_RUSTFLAGS") or (
                name.startswith("CARGO_TARGET_") and name.endswith("_RUSTFLAGS")):
            if re.search(r"(?:^|[\s\x1f=,])-L|link-search", value):
                fail(f"Release environment rejects {name}: native link-search override")


def cache_allowed_roots(stage, target):
    roots = [stage.resolve()]
    if target == "macos-arm64":
        roots.extend(pathlib.Path(path).resolve() for path in ("/usr/bin", "/bin"))
        roots.extend(pathlib.Path(command(args).strip()).resolve() for args in (
            ["xcrun", "--show-sdk-path"], ["xcode-select", "-p"]))
    elif target.startswith("linux-"):
        roots.extend(pathlib.Path(path).resolve() for pattern in (
            "/usr/include", "/usr/lib*", "/lib*", "/usr/bin", "/bin")
                     for path in glob.glob(pattern) if pathlib.Path(path).is_dir())
    else:
        roots.extend(pathlib.Path(os.environ[name]).resolve() for name in (
            "VCToolsInstallDir", "UniversalCRTSdkDir", "WindowsSdkDir") if os.environ.get(name))
    return roots


def python_install_roots():
    """Trust only the interpreter running the build, including a virtualenv's base."""
    executable_dir = pathlib.Path(os.path.realpath(sys.executable)).parent
    install = executable_dir.parent if executable_dir.name.lower() in ("bin", "scripts") else executable_dir
    return list(dict.fromkeys([install, pathlib.Path(sys.base_prefix).resolve(), pathlib.Path(sys.prefix).resolve()]))


def check_cmake_cache(text, stage, target, roots=None, python_prefix=None):
    # Cache values are compared resolved, so caller-supplied roots must be too.
    roots = cache_allowed_roots(stage, target) if roots is None else [root.resolve() for root in roots]
    python_roots = python_install_roots() if python_prefix is None else [root.resolve() for root in (
        python_prefix if isinstance(python_prefix, (list, tuple)) else [python_prefix])]
    violations = []
    package_keys = {"protobuf_DIR", "Protobuf_DIR", "absl_DIR", "re2_DIR"}
    suffix = re.compile(r"(?:_DIR|_INCLUDE_DIRS?|_LIBRARY|_LIBRARIES|_LIBRARY_RELEASE|_EXECUTABLE)$")
    for line in text.splitlines():
        if line.startswith(("//", "#")) or "=" not in line or ":" not in line.split("=", 1)[0]:
            continue
        key, value = line.split("=", 1)
        key = key.rsplit(":", 1)[0]
        if not suffix.search(key):
            continue
        for item in value.split(";"):
            if not item and key in package_keys:
                violations.append(f"CMakeCache {key}={item}: outside allowed roots")
            if not item or item.endswith("-NOTFOUND") or item == "NOTFOUND":
                continue
            path = pathlib.Path(item)
            allowed = [stage.resolve()] if key in package_keys else roots
            if "PYTHON" in key.upper() and key.endswith("_EXECUTABLE"):
                allowed = [*allowed, *python_roots]
            if (path.is_absolute() or key in package_keys) and (
                    not path.is_absolute() or not any(path.resolve().is_relative_to(root) for root in allowed)):
                violations.append(f"CMakeCache {key}={item}: outside allowed roots")

    if violations:
        fail("CMake cache violations:\n" + "\n".join(violations))


def verified_outputs(lib_path, target):
    spec = TARGETS[target]
    if lib_path.name != "Release" or not lib_path.is_dir():
        fail(f"ORT Release directory is missing: {lib_path}")
    build_root = lib_path.parent
    prebuilt.verify_deps_alias(lib_path)
    required = [lib_path / spec["static_lib"].format(f"onnxruntime_{name}") for name in EXPECTED_ORT_LIBS]
    required.extend(lib_path / dep for dep in spec["deps"])
    for path in required:
        if not path.is_file() or path.stat().st_size == 0:
            fail(f"Required ORT static library is missing: {path}")
    dynamic = sorted({path.name for path in lib_path.rglob(spec["dynamic_glob"])}
                     - set(spec["dynamic_allowed"]))
    if dynamic:
        fail(f"Unexpected ONNX Runtime dynamic library in static build: {', '.join(dynamic)}")
    settings = (lib_path / "CMakeCache.txt").read_text()
    stage = lib_path.parent.parent
    marker = stage / "complete.json"
    roots, python_prefix = None, None
    if marker.is_file():
        recorded = json.loads(marker.read_text())
        if recorded.get("cmake_cache_sha256") != sha256(lib_path / "CMakeCache.txt"):
            fail("Static ORT CMake cache digest mismatch")
        if not all(recorded.get(key) for key in ("build_stage", "build_roots", "python_prefix")):
            fail("SDK marker lacks producer roots")
        stage = pathlib.Path(recorded.get("build_stage"))
        roots = [pathlib.Path(root) for root in recorded.get("build_roots")]
        prefixes = recorded["python_prefix"]
        python_prefix = [pathlib.Path(root) for root in (prefixes if isinstance(prefixes, list) else [prefixes])]
    check_cmake_cache(settings, stage, target, roots, python_prefix)
    for setting in (
        *spec["cmake_cache"],
        "onnxruntime_BUILD_UNIT_TESTS:BOOL=OFF",
        "onnxruntime_BUILD_SHARED_LIB:BOOL=OFF",
        "onnxruntime_MINIMAL_BUILD:BOOL=OFF",
    ):
        if setting not in settings:
            fail(f"ORT build configuration is missing {setting}")
    libraries = sorted(lib_path.rglob(spec["static_glob"]))
    if any(path.is_symlink() or not path.is_file() for path in libraries):
        fail("Static ORT build contains an unexpected library link")
    return {pathlib.PurePath(path.relative_to(build_root)).as_posix(): sha256(path) for path in libraries}


def prepare(stage, lock, target):
    spec = TARGETS[target]
    downloads = stage / "downloads"
    downloads.mkdir()
    names = archive_names(target)
    for name, filename in names.items():
        download(lock["sources"][name], downloads / filename, target)
    sources = stage / "sources"
    sources.mkdir()
    for name in ("onnxruntime", "onnx", "eigen", "cmake"):
        extract(downloads / names[name], sources / name)
    ort = sole_directory(sources / "onnxruntime")
    onnx = sole_directory(sources / "onnx")
    eigen = sole_directory(sources / "eigen")
    cmake = sole_directory(sources / "cmake") / spec["cmake"]
    onnx_target = ort / "cmake/external/onnx"
    if onnx_target.exists():
        if not onnx_target.is_dir() or any(onnx_target.iterdir()):
            fail("ORT source archive unexpectedly contains the ONNX submodule")
        onnx_target.rmdir()
    onnx.rename(onnx_target)
    tools = stage / "tools"
    tools.mkdir()
    extract(downloads / names["ninja"], tools / "ninja")
    extract(downloads / names["protoc"], tools / "protoc")
    ninja = tools / f"ninja/ninja{spec['exe']}"
    protoc = tools / f"protoc/bin/protoc{spec['exe']}"
    for executable in (cmake, ninja, protoc):
        if not executable.is_file():
            fail(f"Pinned build tool missing: {executable}")
        executable.chmod(executable.stat().st_mode | 0o111)
    command([str(cmake), "--version"])
    command([str(ninja), "--version"])
    command([str(protoc), "--version"])
    lib_path = run_build(stage, ort, cmake, ninja, eigen, spec.get("build_as", target), lock)
    prebuilt.create_deps_alias(stage / "build")
    return lib_path, protoc


def prepare_tool(name, executable, cache_root, lock, target, archive=None):
    """Prepare a pinned build tool from a download or an already verified archive."""
    spec = lock["sources"][name]
    complete = cache_root / f"{name}-{spec['sha256'][:24]}"
    tool = complete / executable
    if tool.is_file():
        return tool
    stage = cache_root / stage_name(name, "")
    stage.mkdir()
    try:
        if archive is None:
            archive = stage / archive_names(target)[name]
            download(spec, archive, target)
        extracted = stage / name
        extract(archive, extracted)
        if name == "cmake":
            extracted = sole_directory(extracted)
        staged = extracted / executable
        if not staged.is_file():
            fail(f"Pinned build tool missing: {staged}")
        staged.chmod(staged.stat().st_mode | 0o111)
        try:
            extracted.rename(complete)
        except OSError:
            if not tool.is_file():
                raise
    finally:
        if stage.exists():
            shutil.rmtree(native_path(stage))
    # Windows may still hold a program just started, so run it only after the move.
    command([str(tool), "--version"])
    return tool


def adopt(complete, fingerprint, lock, target):
    """Verifies a completed cache before reuse; any difference fails closed."""
    marker = complete / "complete.json"
    if not marker.is_file():
        fail(f"Incomplete static ORT cache; refusing to adopt: {complete}")
    recorded = json.loads(marker.read_text())
    if recorded.get("lock_sha256") != hashlib.sha256(
            json.dumps(lock, sort_keys=True).encode()).hexdigest() or recorded.get("target") != target:
        fail("Static ORT cache pinned input mismatch")
    if recorded.get("fingerprint") != fingerprint:
        fail("Static ORT cache fingerprint mismatch")
    outputs = verified_outputs(complete / "build/Release", target)
    if outputs != recorded.get("libraries"):
        fail("Static ORT cache output digest mismatch")
    names = archive_names(target)
    for name, digest in recorded.get("archives", {}).items():
        if name not in lock["sources"] or digest != lock["sources"][name]["sha256"]:
            fail("Static ORT cache archive manifest mismatch")
        archive = complete / "downloads" / names[name]
        if not archive.is_file() or sha256(archive) != digest:
            fail(f"Static ORT cache archive digest mismatch: {name}")
    if set(recorded.get("archives", {})) != set(lock["sources"]):
        fail("Static ORT cache archive manifest is incomplete")
    protoc = complete / f"tools/protoc/bin/protoc{TARGETS[target]['exe']}"
    if not protoc.is_file() or sha256(protoc) != recorded.get("protoc_sha256"):
        fail("Static ORT cache protoc mismatch")


def prepare_cache(cache_root, fingerprint, lock, target, build_only, require_prebuilt):
    with (cache_root / f".ort-{fingerprint}.lock").open("a+b") as guard:
        lock_exclusive(guard)
        complete = cache_root / f"ort-{fingerprint}"
        if complete.exists():
            adopt(complete, fingerprint, lock, target)
        else:
            restored = False if build_only else prebuilt.restore(
                cache_root, fingerprint, lock, target, adopt)
            if restored:
                return complete
            if require_prebuilt:
                fail("Pinned native SDK unavailable (see the line above); publish it from main with native-deps.yml and pin its digest")
            identity = host.host_identity(target, lock["rust_target"])
            check_space(cache_root)
            stage = cache_root / stage_name("ort-", fingerprint)
            stage.mkdir()
            try:
                lib_path, protoc = prepare(stage, lock, target)
                outputs = verified_outputs(lib_path, target)
                record = {
                    "fingerprint": fingerprint, "host": identity, "target": target,
                    "build_stage": str(stage.resolve()),
                    "build_roots": [str(root) for root in cache_allowed_roots(stage, target)],
                    "python_prefix": [str(root) for root in python_install_roots()],
                    "cmake_cache_sha256": sha256(lib_path / "CMakeCache.txt"),
                    "lock_sha256": hashlib.sha256(json.dumps(lock, sort_keys=True).encode()).hexdigest(),
                    "libraries": outputs,
                    "archives": {name: spec["sha256"] for name, spec in lock["sources"].items()},
                    "protoc_sha256": sha256(protoc),
                }
                (stage / "complete.json").write_text(json.dumps(record, sort_keys=True, indent=2) + "\n")
                stage.rename(complete)
            finally:
                if stage.exists():
                    shutil.rmtree(native_path(stage))
        return complete


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--target", choices=sorted(TARGETS),
                        help="native target to prepare (default: this host); must match the host")
    parser.add_argument("--verify-lib-path", type=pathlib.Path,
                        help="read-only inspection of an existing static ORT link directory")
    parser.add_argument("--fingerprint", action="store_true",
                        help="print the cache fingerprint without preparing anything")
    parser.add_argument("--build-only", action="store_true", help="producer: build without downloading")
    parser.add_argument("--require-prebuilt", action="store_true", help="fail if no published asset exists")
    parser.add_argument("--protoc-only", action="store_true",
                        help="prepare only pinned protoc and CMake (enough for cargo check/clippy)")
    args = parser.parse_args()
    target = args.target or host_target()
    if target != host_target():
        fail(f"Static ORT preparation for {target} must run on a {target} host")
    if args.verify_lib_path:
        print(json.dumps({"libraries": verified_outputs(args.verify_lib_path.resolve(), target)},
                         sort_keys=True))
        return
    lock = target_lock(json.loads(LOCK.read_text()), target)
    if args.fingerprint:
        print(prebuilt.key(SCRIPT, lock, target))
        return
    if not args.protoc_only:
        release_env_preflight(os.environ)
    host.rust_identity(lock["rust_target"])
    cache_root = root_for_target()
    cache_root.mkdir(parents=True, exist_ok=True)
    cmake = TARGETS[target]["cmake"]
    if args.protoc_only:
        print(json.dumps({
            "protoc": str(prepare_tool("protoc", f"bin/protoc{TARGETS[target]['exe']}",
                                       cache_root, lock, target)),
            "cmake": str(prepare_tool("cmake", cmake, cache_root, lock, target)),
        }, sort_keys=True))
        return
    fingerprint = prebuilt.key(SCRIPT, lock, target)
    require_prebuilt = args.require_prebuilt or (
        not target.startswith("windows-") and os.environ.get("GITHUB_ACTIONS") == "true" and not args.build_only)
    complete = prepare_cache(cache_root, fingerprint, lock, target, args.build_only, require_prebuilt)
    print(json.dumps({
        "ort_lib_path": str(complete / "build/Release"),
        "protoc": str(complete / f"tools/protoc/bin/protoc{TARGETS[target]['exe']}"),
        "cmake": str(prepare_tool("cmake", cmake, cache_root, lock, target,
                                  complete / "downloads" / archive_names(target)["cmake"])),
        "fingerprint": fingerprint,
    }, sort_keys=True))


if __name__ == "__main__":
    try:
        main()
    except Exception as error:
        print(f"static ORT preparation failed: {error}", file=sys.stderr)
        sys.exit(1)
