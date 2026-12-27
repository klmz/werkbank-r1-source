#!/usr/bin/env python3
"""Signs an update for the firmware to fetch, in the format r1_funcore::domain::update reads.

R1_UPDATE_KEY holds the private key: an Ed25519 seed of 32 random bytes in hex, as `openssl rand -hex 32` makes one.

signupdate.py key                      prints the public key the firmware is built with
signupdate.py release BUILD DIRECTORY  writes DIRECTORY/update.txt over its vbmeta.img, dtbo.img and boot.img
"""
import hashlib
import os
import pathlib
import sys

from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
from cryptography.hazmat.primitives.serialization import Encoding, PublicFormat

PARTITIONS = ["vbmeta", "dtbo", "boot"]


def private_key():
    text = os.environ.get("R1_UPDATE_KEY", "").strip()
    try:
        seed = bytes.fromhex(text)
    except ValueError:
        seed = b""
    if len(seed) != 32:
        sys.exit("R1_UPDATE_KEY is not 64 hex digits; make one with: openssl rand -hex 32")
    return Ed25519PrivateKey.from_private_bytes(seed)


def main(arguments):
    match arguments:
        case ["key"]:
            print(private_key().public_key().public_bytes(Encoding.Raw, PublicFormat.Raw).hex())
        case ["release", build, directory]:
            directory = pathlib.Path(directory)
            lines = ["werkbank-r1 update 1", f"build {int(build)}"]
            for partition in PARTITIONS:
                image = (directory / f"{partition}.img").read_bytes()
                lines.append(f"{partition} {len(image)} {hashlib.sha256(image).hexdigest()}")
            body = "".join(f"{line}\n" for line in lines)
            signature = private_key().sign(body.encode()).hex()
            (directory / "update.txt").write_text(f"signature {signature}\n{body}")
        case _:
            sys.exit(__doc__)


main(sys.argv[1:])
