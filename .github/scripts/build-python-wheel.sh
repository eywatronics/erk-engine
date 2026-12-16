#!/usr/bin/env bash
# The Python wheel, from a release build of the C ABI library, and its
# proof (M6.2): the binding is staged, the package's own backend makes the
# wheel, auditwheel gives a Linux wheel its manylinux tag after checking
# the library's glibc symbols against it, and the wheel is installed into
# a new virtual environment where the binding's tests run against it, from
# a directory with no copy of the package in it.
#
#   build-python-wheel.sh <library> <new directory>
#
# The wheel ends up in <new directory>/wheelhouse. PYTHON names the
# interpreter (default: python).
set -euo pipefail

library=$1
work=$2
python=${PYTHON:-python}
if [ -e "$work" ]; then
  echo "$work exists: the wheel is built in a new directory"
  exit 1
fi

bash .github/scripts/stage-python-binding.sh "$library" "$work/stage"
"$python" -m pip wheel --no-deps --wheel-dir "$work/dist" "$work/stage"

mkdir -p "$work/wheelhouse"
case "$(uname -s)" in
  Linux)
    # manylinux_2_28: glibc 2.28 and newer (RHEL 8, Debian 10, Ubuntu
    # 18.10 on). repair fails if the library needs a newer glibc symbol.
    auditwheel repair --plat manylinux_2_28_x86_64 --wheel-dir "$work/wheelhouse" "$work"/dist/*.whl
    ;;
  *)
    cp "$work"/dist/*.whl "$work/wheelhouse/"
    ;;
esac

wheels=("$work"/wheelhouse/*.whl)
if [ "${#wheels[@]}" -ne 1 ]; then
  echo "expected one wheel, got: ${wheels[*]}"
  exit 1
fi
wheel=${wheels[0]}
echo "wheel: $(basename "$wheel")"
case "$(basename "$wheel")" in
  erk_engine-*-py3-none-manylinux_2_28_x86_64.whl | erk_engine-*-py3-none-win_amd64.whl) ;;
  *)
    echo "the wheel's name is not a supported platform's"
    exit 1
    ;;
esac
# The library is the wheel's one binary: auditwheel grafts any other shared
# library it needs into a .libs directory, which would be a dependency
# nobody reviewed.
listing=$("$python" -m zipfile -l "$wheel")
echo "$listing"
if echo "$listing" | grep -q '\.libs/'; then
  echo "auditwheel grafted libraries into the wheel"
  exit 1
fi

"$python" -m venv "$work/clean"
if [ -x "$work/clean/bin/python" ]; then
  clean=$work/clean/bin/python
else
  clean=$work/clean/Scripts/python.exe
fi
pytest=$(grep -E '^pytest==' bindings/python/requirements-test.txt)
"$clean" -m pip install "$wheel" "$pytest"

mkdir "$work/installed"
cp -R "$work/stage/tests" "$work/stage/examples" "$work/stage/README.md" "$work/installed/"
cd "$work/installed"
"$clean" -I -c 'import erk, pathlib, sys; path = pathlib.Path(erk.__file__); print(path); sys.exit("site-packages" not in path.parts)'
# The window's cases need a display, and the backend's tests the source
# tree: the rust-checks job runs both.
"$clean" -m pytest -q -p no:cacheprovider --ignore=tests/test_window.py --ignore=tests/test_wheel.py tests
