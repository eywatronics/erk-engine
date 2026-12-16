"""The Python package's build backend (PEP 517): a wheel of the package as
staged, the library CI built in it (M6 plan, decision 2).

The package holds a compiled library and cffi's generated declarations, so
the wheel is per platform and not per Python version: `py3-none-<platform>`.
Nothing is compiled here and nothing is downloaded; the backend needs only
the standard library. It refuses a package that is not staged (no library,
no generated module) and one with two libraries: what goes into a wheel is
exactly what .github/scripts/stage-python-binding.sh put there.

There is no source distribution: Erk's library is built from the Rust
workspace, which a Python build must never need.
"""

from __future__ import annotations

import base64
import hashlib
import io
import sysconfig
import tomllib
import zipfile
from pathlib import Path

LIBRARIES = ("erk_ffi.dll", "liberk_ffi.so", "liberk_ffi.dylib")
# The package's files besides its library, all of which the wheel needs.
PACKAGE = ("__init__.py", "lowlevel.py", "_erk_cffi.py", "erk.h")
LICENSES = ("LICENSE-MIT", "LICENSE-APACHE")
# A fixed time for every entry, so that the same files make the same wheel.
EPOCH = (1980, 1, 1, 0, 0, 0)


class StagingError(Exception):
    pass


def _project(root: Path) -> dict:
    with open(root / "pyproject.toml", "rb") as file:
        return tomllib.load(file)["project"]


def _library(package: Path) -> Path:
    found = [package / name for name in LIBRARIES if (package / name).is_file()]
    if len(found) != 1:
        raise StagingError(
            f"a wheel holds one library, and {package} has {len(found)}"
            f" ({', '.join(path.name for path in found) or 'none'}): stage the package"
            " with .github/scripts/stage-python-binding.sh"
        )
    return found[0]


def platform_tag() -> str:
    """This machine's wheel platform: `win_amd64`, `linux_x86_64`. A Linux
    wheel is given its manylinux tag by auditwheel afterwards, which checks
    the library's glibc symbols against it."""
    return sysconfig.get_platform().replace("-", "_").replace(".", "_")


def _metadata(project: dict, readme: str) -> str:
    lines = [
        "Metadata-Version: 2.1",
        f"Name: {project['name']}",
        f"Version: {project['version']}",
        f"Summary: {project['description']}",
        f"License: {project['license']}",
        f"Requires-Python: {project['requires-python']}",
    ]
    lines += [f"Requires-Dist: {dependency}" for dependency in project["dependencies"]]
    lines += [f"Project-URL: {name}, {url}" for name, url in project.get("urls", {}).items()]
    lines.append("Description-Content-Type: text/markdown")
    return "\n".join(lines) + "\n\n" + readme


def _record_line(name: str, data: bytes) -> str:
    digest = base64.urlsafe_b64encode(hashlib.sha256(data).digest()).rstrip(b"=").decode()
    return f"{name},sha256={digest},{len(data)}"


def build(root: Path, wheel_directory: Path) -> str:
    """The wheel of the package staged at `root`, written into
    `wheel_directory`; its file name."""
    project = _project(root)
    package = root / "erk"
    library = _library(package)
    missing = [name for name in PACKAGE if not (package / name).is_file()]
    missing += [name for name in LICENSES if not (root / name).is_file()]
    if missing:
        raise StagingError(f"{root} has no {', '.join(missing)}: stage the package")

    name = project["name"].replace("-", "_")
    version = project["version"]
    dist_info = f"{name}-{version}.dist-info"
    tag = f"py3-none-{platform_tag()}"
    files: list[tuple[str, bytes, int]] = []
    for entry in (*PACKAGE, library.name):
        mode = 0o755 if entry == library.name else 0o644
        files.append((f"erk/{entry}", (package / entry).read_bytes(), mode))
    for entry in LICENSES:
        files.append((f"{dist_info}/licenses/{entry}", (root / entry).read_bytes(), 0o644))
    readme = (root / project["readme"]).read_text(encoding="utf-8")
    files.append((f"{dist_info}/METADATA", _metadata(project, readme).encode(), 0o644))
    wheel = f"Wheel-Version: 1.0\nGenerator: erk_wheel\nRoot-Is-Purelib: false\nTag: {tag}\n"
    files.append((f"{dist_info}/WHEEL", wheel.encode(), 0o644))
    record = [_record_line(entry, data) for entry, data, _mode in files]
    record.append(f"{dist_info}/RECORD,,")
    files.append((f"{dist_info}/RECORD", ("\n".join(record) + "\n").encode(), 0o644))

    filename = f"{name}-{version}-{tag}.whl"
    buffer = io.BytesIO()
    with zipfile.ZipFile(buffer, "w", zipfile.ZIP_DEFLATED) as archive:
        for entry, data, mode in files:
            info = zipfile.ZipInfo(entry, EPOCH)
            info.external_attr = (0o100000 | mode) << 16
            info.compress_type = zipfile.ZIP_DEFLATED
            archive.writestr(info, data)
    wheel_directory.mkdir(parents=True, exist_ok=True)
    (wheel_directory / filename).write_bytes(buffer.getvalue())
    return filename


# PEP 517's hooks.


def get_requires_for_build_wheel(config_settings=None) -> list[str]:
    return []


def build_wheel(wheel_directory, config_settings=None, metadata_directory=None) -> str:
    return build(Path.cwd(), Path(wheel_directory))


def build_sdist(sdist_directory, config_settings=None) -> str:
    raise StagingError(
        "Erk's Python package has no source distribution: its library is built"
        " from the Rust workspace, and a wheel holds it"
    )
