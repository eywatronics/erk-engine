"""The package's build backend (M6.2, backend/erk_wheel.py): the wheel
holds exactly the staged package, its RECORD is right, its tag is the
platform's and no Python version's, and a package that is not staged, or
has two libraries, makes no wheel.

The backend is in the source tree, not in the installed package: this file
runs where the binding is staged (CI's rust-checks), not against the wheel.
"""

from __future__ import annotations

import base64
import hashlib
import shutil
import sys
import zipfile
from pathlib import Path

import pytest

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "backend"))

import erk_wheel  # noqa: E402

PYPROJECT = """
[project]
name = "erk-engine"
version = "1.2.3"
description = "Erk"
readme = "README.md"
requires-python = ">=3.11"
dependencies = ["cffi>=2.0"]
license = "MIT OR Apache-2.0"

[project.urls]
Repository = "https://example.invalid/erk"
"""


@pytest.fixture
def staged(tmp_path: Path) -> Path:
    """A package as the staging script leaves it, with small stand-ins."""
    root = tmp_path / "stage"
    package = root / "erk"
    package.mkdir(parents=True)
    for name in erk_wheel.PACKAGE:
        (package / name).write_text(f"# {name}\n")
    (package / "liberk_ffi.so").write_bytes(b"\x7fELF library")
    (root / "pyproject.toml").write_text(PYPROJECT)
    (root / "README.md").write_text("# Erk\n\nçizer.\n", encoding="utf-8")
    for name in erk_wheel.LICENSES:
        (root / name).write_text(f"{name}\n")
    # What the wheel must leave out.
    (root / "tests").mkdir()
    (root / "tests" / "test_x.py").write_text("")
    (root / "build_ffi.py").write_text("")
    (package / "__pycache__").mkdir()
    (package / "__pycache__" / "x.pyc").write_bytes(b"")
    return root


def test_the_wheel_holds_the_package_and_its_metadata(staged, tmp_path):
    name = erk_wheel.build(staged, tmp_path / "dist")
    assert name == f"erk_engine-1.2.3-py3-none-{erk_wheel.platform_tag()}.whl"
    with zipfile.ZipFile(tmp_path / "dist" / name) as wheel:
        names = wheel.namelist()
        assert sorted(names) == sorted(
            [f"erk/{entry}" for entry in (*erk_wheel.PACKAGE, "liberk_ffi.so")]
            + [f"erk_engine-1.2.3.dist-info/licenses/{entry}" for entry in erk_wheel.LICENSES]
            + [f"erk_engine-1.2.3.dist-info/{entry}" for entry in ("METADATA", "WHEEL", "RECORD")]
        )
        metadata = wheel.read("erk_engine-1.2.3.dist-info/METADATA").decode()
        assert "Name: erk-engine\n" in metadata
        assert "Version: 1.2.3\n" in metadata
        assert "Requires-Python: >=3.11\n" in metadata
        assert "Requires-Dist: cffi>=2.0\n" in metadata
        assert "License: MIT OR Apache-2.0\n" in metadata
        assert "Project-URL: Repository, https://example.invalid/erk\n" in metadata
        assert metadata.endswith("\n\n# Erk\n\nçizer.\n")
        info = wheel.read("erk_engine-1.2.3.dist-info/WHEEL").decode()
        assert "Root-Is-Purelib: false\n" in info
        assert f"Tag: py3-none-{erk_wheel.platform_tag()}\n" in info
        # The library is executable, the rest is not.
        modes = {entry.filename: entry.external_attr >> 16 for entry in wheel.infolist()}
        assert modes["erk/liberk_ffi.so"] & 0o777 == 0o755
        assert modes["erk/lowlevel.py"] & 0o777 == 0o644


def test_record_has_every_file_and_its_hash(staged, tmp_path):
    name = erk_wheel.build(staged, tmp_path)
    with zipfile.ZipFile(tmp_path / name) as wheel:
        record = wheel.read("erk_engine-1.2.3.dist-info/RECORD").decode().splitlines()
        listed = {}
        for line in record:
            path, digest, size = line.rsplit(",", 2)
            listed[path] = (digest, size)
        assert set(listed) == set(wheel.namelist())
        assert listed["erk_engine-1.2.3.dist-info/RECORD"] == ("", "")
        for path, (digest, size) in listed.items():
            if path.endswith("RECORD"):
                continue
            data = wheel.read(path)
            expected = base64.urlsafe_b64encode(hashlib.sha256(data).digest()).rstrip(b"=")
            assert digest == "sha256=" + expected.decode(), path
            assert int(size) == len(data), path


def test_the_same_files_make_the_same_wheel(staged, tmp_path):
    first = erk_wheel.build(staged, tmp_path / "one")
    second = erk_wheel.build(staged, tmp_path / "two")
    assert (tmp_path / "one" / first).read_bytes() == (tmp_path / "two" / second).read_bytes()
    # Not by the luck of one second: no entry carries the time of the build.
    with zipfile.ZipFile(tmp_path / "one" / first) as wheel:
        assert {entry.date_time for entry in wheel.infolist()} == {erk_wheel.EPOCH}


def test_a_package_without_a_library_makes_no_wheel(staged, tmp_path):
    (staged / "erk" / "liberk_ffi.so").unlink()
    with pytest.raises(erk_wheel.StagingError, match="none"):
        erk_wheel.build(staged, tmp_path / "dist")
    assert not (tmp_path / "dist").exists()


def test_a_package_with_two_libraries_makes_no_wheel(staged, tmp_path):
    shutil.copy(staged / "erk" / "liberk_ffi.so", staged / "erk" / "erk_ffi.dll")
    with pytest.raises(erk_wheel.StagingError, match="has 2"):
        erk_wheel.build(staged, tmp_path / "dist")


@pytest.mark.parametrize("missing", ["erk/_erk_cffi.py", "erk/erk.h", "LICENSE-APACHE"])
def test_a_package_not_staged_makes_no_wheel(staged, tmp_path, missing):
    (staged / missing).unlink()
    with pytest.raises(erk_wheel.StagingError, match=Path(missing).name):
        erk_wheel.build(staged, tmp_path / "dist")


def test_there_is_no_source_distribution(tmp_path):
    with pytest.raises(erk_wheel.StagingError, match="no source distribution"):
        erk_wheel.build_sdist(str(tmp_path))
    assert erk_wheel.get_requires_for_build_wheel() == []
