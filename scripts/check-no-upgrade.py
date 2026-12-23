#!/usr/bin/env python3
"""Fails if a contract WASM can replace its own code (#467).

A Soroban contract changes its own executable only by importing one of the
host functions below. The check reads the WASM import section, so it covers
what was compiled rather than what the source says.

    scripts/check-no-upgrade.py path/to/contract.wasm
"""
import sys

# soroban-env-common env.json: (module export, function export) -> name.
UPGRADE_HOST_FUNCTIONS = {
    ("l", "6"): "update_current_contract_wasm",
    ("l", "j"): "update_current_contract_executable_ref",
}


def leb128(data, pos):
    result = shift = 0
    while True:
        byte = data[pos]
        pos += 1
        result |= (byte & 0x7F) << shift
        if not byte & 0x80:
            return result, pos
        shift += 7


def name(data, pos):
    length, pos = leb128(data, pos)
    return data[pos : pos + length].decode("utf-8"), pos + length


def imports(data):
    """Yields (module, field) for every import of a WASM binary."""
    if data[:4] != b"\0asm":
        raise ValueError("not a WASM binary")
    pos = 8
    while pos < len(data):
        section = data[pos]
        size, pos = leb128(data, pos + 1)
        end = pos + size
        if section == 2:  # import section
            count, pos = leb128(data, pos)
            for _ in range(count):
                module, pos = name(data, pos)
                field, pos = name(data, pos)
                kind = data[pos]
                pos += 1
                if kind == 0:  # function: type index
                    _, pos = leb128(data, pos)
                elif kind == 1:  # table: element type, limits
                    pos += 1
                    flag = data[pos]
                    pos += 1
                    _, pos = leb128(data, pos)
                    if flag & 1:
                        _, pos = leb128(data, pos)
                elif kind == 2:  # memory: limits
                    flag = data[pos]
                    pos += 1
                    _, pos = leb128(data, pos)
                    if flag & 1:
                        _, pos = leb128(data, pos)
                elif kind == 3:  # global: type, mutability
                    pos += 2
                else:
                    raise ValueError(f"unknown import kind {kind}")
                yield module, field
            return
        pos = end


def main():
    if len(sys.argv) != 2:
        print(__doc__, file=sys.stderr)
        return 2
    with open(sys.argv[1], "rb") as handle:
        data = handle.read()
    found = [
        UPGRADE_HOST_FUNCTIONS[key]
        for key in imports(data)
        if key in UPGRADE_HOST_FUNCTIONS
    ]
    if found:
        print(f"error: {sys.argv[1]} can replace its own code: {', '.join(found)}")
        return 1
    print(f"ok: {sys.argv[1]} imports no upgrade host function")
    return 0


if __name__ == "__main__":
    sys.exit(main())
