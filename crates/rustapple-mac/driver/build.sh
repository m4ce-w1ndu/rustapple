#!/bin/sh
# Makes driver.bin from driver.s (REQ-MAC-014). It needs the GNU assembler for
# the 68000, which Debian has in the package binutils-m68k-linux-gnu.
set -e
cd "$(dirname "$0")"
object=$(mktemp)
trap 'rm -f "$object"' EXIT
m68k-linux-gnu-as -m68000 --fatal-warnings -o "$object" driver.s
m68k-linux-gnu-objcopy -O binary -j .text "$object" driver.bin
