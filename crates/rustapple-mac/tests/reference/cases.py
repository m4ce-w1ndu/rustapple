#!/usr/bin/env python3
"""Makes random instructions for the test of the 68030 (REQ-MAINT-002).

Usage: cases.py KIND COUNT SEED END > cases

KIND is `integer` or `float`. END is the address where the runner continues
after an instruction. It prints this address when it ends, so the first run uses
an empty file.

A case has 32 bytes of code, the registers D0 to D7 and A0 to A7, the flags as a
long word, FPCR, FPSR, eight registers of 12 bytes for the coprocessor, and 4096
bytes of memory at $40000000. A result has the number of the signal or zero, the
same registers and the memory. Everything is in the byte order of the 68k.
"""

import random
import struct
import sys

BASE = 0x40000000

kind, count, seed, end = sys.argv[1], int(sys.argv[2]), sys.argv[3], int(sys.argv[4], 0)
rng = random.Random(seed)


def place():
    """Returns an address in the middle of the memory."""
    return BASE + 0x400 + rng.randrange(0x800)


def number():
    """Returns a value that is often at the edge of something."""
    return rng.choice([
        rng.getrandbits(32), rng.getrandbits(32), rng.getrandbits(8),
        rng.randrange(-300, 300) & 0xFFFFFFFF,
        rng.choice([0, 1, 0x7F, 0x80, 0xFF, 0x7FFF, 0x8000, 0xFFFF, 0x7FFFFFFF,
                    0x80000000, 0xFFFFFFFF, 0xFFFF8000, 0x00010000]),
    ])


def extension():
    """Returns the words of an index with everything the 68030 allows."""
    index = rng.randrange(8) << 12 | rng.randrange(4) << 9
    if rng.random() < 0.4:
        # The index is a small number, see `registers`.
        return [index | 0x0800 | rng.getrandbits(8)]
    word = index | 0x0900 | rng.choice([0, 0x40]) | rng.choice([0x10, 0x20, 0x30])
    outer = rng.choice([0, 0, 1, 2, 3, 5, 6, 7])
    if word & 0x40:
        outer &= 3
    words = [word | outer]
    for size in (word >> 4 & 3, outer & 3):
        value = rng.randrange(-200, 200)
        if size == 2:
            words.append(value & 0xFFFF)
        elif size == 3:
            words += [value >> 16 & 0xFFFF, value & 0xFFFF]
    return words


def operand(size, modes):
    """Returns the field and the words for one of some addressing modes."""
    mode = rng.choice(modes)
    # In qemu, the coprocessor moves the stack pointer by a single byte.
    register = rng.randrange(7 if kind == "float" and size == 8 else 8)
    if mode < 5:
        return mode << 3 | register, []
    if mode == 5:
        return 0x28 | register, [rng.randrange(-256, 256) & 0xFFFF]
    if mode == 6:
        return 0x30 | register, extension()
    if mode == 7:
        address = place()
        return 0x39, [address >> 16, address & 0xFFFF]
    if size == 8:
        return 0x3C, [rng.getrandbits(8)]
    if size == 96:
        # Random bits would seldom be a proper number.
        return 0x3C, struct.unpack(">6H", value80())
    return 0x3C, [rng.getrandbits(16) for _ in range(size // 16)]


ANY = [0, 0, 1, 2, 3, 4, 5, 6, 6, 7, 8]
DATA = [0, 0, 2, 3, 4, 5, 6, 6, 7, 8]
CHANGE = [0, 0, 2, 3, 4, 5, 6, 6, 7]
MEMORY = [2, 3, 4, 5, 6, 6, 7]
CONTROL = [2, 5, 6, 6, 7]


def integer():
    """Returns the words of an instruction for whole numbers."""
    r, s = rng.randrange(8), rng.randrange(8)
    b = rng.randrange(3)
    bits = [8, 16, 32][b]
    choice = rng.randrange(34)

    def usual(opcode, size, modes, *words):
        field, more = operand(size, modes)
        return [opcode | field, *words, *more]

    if choice < 6:  # two values
        group = rng.choice([0x8, 0x9, 0xB, 0xC, 0xD])
        return usual(group << 12 | r << 9 | b << 6, bits, DATA)
    if choice < 9:  # move
        source, more = operand(bits, DATA if b == 0 else ANY)
        target, rest = operand(bits, CHANGE)
        return [[1, 3, 2][b] << 12 | (target & 7) << 9 | (target >> 3) << 6 | source, *more, *rest]
    if choice == 9:  # immediate
        value = [rng.getrandbits(8 if b == 0 else 16) for _ in range(2 if b == 2 else 1)]
        return usual(rng.choice([0, 2, 4, 6, 10, 12]) << 8 | b << 6, bits, CHANGE, *value)
    if choice == 10:  # one value
        return usual(rng.choice([0x4000, 0x4200, 0x4400, 0x4600]) | b << 6, bits, CHANGE)
    if choice == 11:
        return usual(0x4A00 | b << 6, bits, DATA if b == 0 else ANY)
    if choice < 14:  # shift
        return [0xE000 | r << 9 | rng.getrandbits(1) << 8 | b << 6 | rng.getrandbits(3) << 3 | s]
    if choice == 14:
        # qemu mixes up arithmetic and logical shifts here, so only rotate.
        return usual(0xE0C0 | rng.choice([4, 5, 6, 7]) << 8, 16, MEMORY)
    if choice < 21:  # bit fields
        action = rng.randrange(8)
        word = r << 12 | rng.getrandbits(12)
        if rng.random() < 0.6:
            return [0xE8C0 | action << 8 | s, word]
        return usual(0xE8C0 | action << 8, 32, CONTROL, word & ~0x0800)
    if choice < 23:  # multiply
        return usual(0x4C00, 32, DATA, r << 12 | rng.choice([0, 0x800, 0x400, 0xC00]) | s)
    if choice < 25:  # divide
        return usual(0x4C40, 32, DATA, r << 12 | rng.choice([0, 0x800, 0x400, 0xC00]) | s)
    if choice == 25:  # CAS
        # qemu moves the stack pointer by a single byte here as well.
        return usual(0x08C0 | (b + 1) << 9, bits, MEMORY if b else [2, 5, 6, 7], r << 6 | s)
    if choice == 26:  # CHK2, of which qemu knows only the form for bytes
        return usual(0x00C0, 8, CONTROL, rng.randrange(16) << 12 | 0x800)
    # qemu does not know PACK and UNPK.
    if choice in (27, 28):  # extend, link, unlink and return
        return rng.choice([[0x49C0 | s], [0x4808 | s, 0xFFFF, rng.getrandbits(8) | 0xFF00],
                           [0x4E50 | s, rng.getrandbits(8)], [0x4880 | s], [0x48C0 | s]])
    if choice == 29:  # address
        return usual(0x41C0 | r << 9, 32, CONTROL)
    if choice == 30:  # registers
        down = rng.random() < 0.5
        list_ = rng.getrandbits(16)
        if down:
            return usual(0x4880 | rng.choice([0, 0x40]), 32, [2, 4, 4, 5, 6, 7], list_)
        return usual(0x4C80 | rng.choice([0, 0x40]), 32, [2, 3, 3, 5, 6, 7], list_)
    if choice == 31:  # conditions
        return rng.choice([usual(0x50C0 | rng.randrange(16) << 8, 8, CHANGE),
                           [0x50FC | rng.randrange(16) << 8],
                           usual(0x42C0, 16, CHANGE)])
    if choice == 32:  # check and small division
        return rng.choice([usual(0x4100 | r << 9, 32, DATA), usual(0x4180 | r << 9, 16, DATA),
                           usual(0x80C0 | r << 9 | rng.choice([0, 0x100]), 16, DATA)])
    # Chains, but qemu moves the stack pointer by a single byte.
    r, s = rng.randrange(7), rng.randrange(7)
    return [rng.choice([0x9100, 0xD100]) | r << 9 | b << 6 | rng.choice([0, 8]) | s]


def value80():
    """Returns a number for the coprocessor."""
    choice = rng.randrange(12)
    sign = rng.getrandbits(1) << 15
    if choice == 0:
        exponent, mantissa = 0, 0
    elif choice == 1:
        exponent, mantissa = 0x7FFF, 0
    elif choice == 2:
        exponent, mantissa = 0x7FFF, 3 << 62 | rng.getrandbits(60)
    elif choice < 5:
        whole = rng.randrange(1, 1 << rng.randrange(1, 33))
        shift = 64 - whole.bit_length()
        exponent, mantissa = 0x3FFF + 63 - shift, whole << shift
    elif choice < 10:
        exponent = 0x3FFF + rng.randrange(-20, 20)
        mantissa = 1 << 63 | rng.getrandbits(63)
        if choice == 9:
            mantissa &= ~0xFFFFFFFF
    else:
        exponent = rng.randrange(1, 0x7FFF)
        mantissa = 1 << 63 | rng.getrandbits(63)
    return struct.pack(">HHQ", sign | exponent, 0, mantissa)


ARITHMETIC = [0x00, 0x01, 0x03, 0x04, 0x18, 0x1A, 0x1E, 0x1F, 0x20, 0x20, 0x22, 0x22,
              0x23, 0x23, 0x28, 0x28, 0x38, 0x3A, 0x24, 0x27, 0x26, 0x21, 0x25]


def floating():
    """Returns the words of an instruction for the coprocessor."""
    r, s = rng.randrange(8), rng.randrange(8)
    choice = rng.randrange(10)
    if choice < 5:
        return [0xF200, s << 10 | r << 7 | rng.choice(ARITHMETIC)]
    # Long, single, extended, word, double, byte.
    form, bits = rng.choice([(0, 32), (1, 32), (2, 96), (4, 16), (5, 64), (6, 8)])
    memory = [2, 3, 4, 5, 6, 7]
    modes = memory + [0, 0] if bits <= 32 else memory
    if choice < 7:
        field, more = operand(bits, modes + [8] if bits > 8 else modes)
        return [0xF200 | field, 0x4000 | form << 10 | r << 7 | rng.choice(ARITHMETIC), *more]
    if choice < 9:
        field, more = operand(bits, modes)
        return [0xF200 | field, 0x6000 | form << 10 | r << 7, *more]
    return rng.choice([
        [0xF240 | s, rng.randrange(32)],
        [0xF200, 0x5C00 | r << 7 | rng.choice([0, 0x0B, 0x0C, 0x0D, 0x0E, 0x0F, 0x30, 0x31, 0x32, 0x33, 0x3B])],
        [0xF210 | s, 0xF000 | rng.randrange(1, 256)],
        [0xF210 | s, 0xD000 | rng.randrange(1, 256)],
        [0xF220 | s, 0xE000 | rng.randrange(1, 256)],
    ])


def main():
    """Writes the cases."""
    out = sys.stdout.buffer
    for _ in range(count):
        words = integer() if kind == "integer" else floating()
        code = struct.pack(f">{len(words)}H", *words) + struct.pack(">HI", 0x4EF9, end)
        # Data registers are small numbers half of the time, so that they can
        # be an index.
        data = [number() if rng.random() < 0.6 else rng.randrange(-100, 100) & 0xFFFFFFFF
                for _ in range(8)]
        addresses = [place() for _ in range(8)]
        memory = bytearray()
        while len(memory) < 4096:
            if kind == "float" and rng.random() < 0.3 and len(memory) < 4080:
                memory += value80()
            elif rng.random() < 0.5:
                memory += struct.pack(">I", place())
            else:
                memory += struct.pack(">I", number())
        out.write(code.ljust(32, b"\0"))
        out.write(struct.pack(">16I", *data, *addresses))
        fpcr = rng.choice([0, 0, 0x10, 0x20, 0x30, 0x40, 0x80]) if kind == "float" else 0
        out.write(struct.pack(">III", rng.getrandbits(5), fpcr, 0))
        out.write(b"".join(value80() for _ in range(8)))
        out.write(memory[:4096])


main()
