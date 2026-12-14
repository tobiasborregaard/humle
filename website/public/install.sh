#!/bin/sh
# humle installer: PLACEHOLDER.
#
# The real script is provided by the release agent (branch `release`, the xtask that publishes
# humle_<version>_<os>_<arch>.tar.gz to https://dl.brbb.dk/humle/). Replace this file with it
# before deploying; until then it installs nothing.
#
#   curl -fsSL https://humle.brbb.dk/install.sh | sh
set -eu
echo "humle: the installer is not published yet." >&2
echo "humle: see https://humle.brbb.dk/docs/getting-started/install/ to build from source," >&2
echo "humle: or download a release by hand from https://dl.brbb.dk/humle/ once one is listed." >&2
exit 1
