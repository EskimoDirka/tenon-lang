#!/bin/sh
# Runs the serial port driver on an emulated PC and compares every byte that arrives.
# Needs cc, python3 and qemu-system-x86_64. Usage: tests/com1/run.sh DIR, where DIR holds com1.s and com1.h from `tenon build`.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
out=$(mktemp -d)
trap 'rm -rf "$out"' EXIT
cc -c "$1/com1.s" -o "$out/com1.o"
cc -c "$here/start.S" -o "$out/start.o"
cc -I "$1" -O1 -ffreestanding -fno-pic -fno-stack-protector -fcf-protection=none -mno-red-zone -mgeneral-regs-only -c "$here/main.c" -o "$out/main.o"
ld -n -Ttext-segment=0x100000 --section-start=.boot=0x100000 -e _start "$out/start.o" "$out/main.o" "$out/com1.o" -o "$out/elf64"
objcopy -O elf32-i386 "$out/elf64" "$out/kernel"
status=0
timeout 60 qemu-system-x86_64 -accel tcg -cpu qemu64 -m 16 -display none -monitor none -nic none -no-reboot \
    -serial "file:$out/got" -device isa-debug-exit,iobase=0xf4,iosize=1 -kernel "$out/kernel" || status=$?
[ "$status" = 1 ] || { echo "the driver returned wrong numbers, or the PC did not stop: status $status"; exit 1; }
python3 -I - "$out/got" <<'PY'
import sys
got = open(sys.argv[1], "rb").read()
text = b"Tenon says hello.\n"
want = text + bytes(range(256))
assert got in (want, want + text[:1]), got
print(f"ok: {len(got)} bytes arrived as sent")
PY
