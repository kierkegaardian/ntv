#!/usr/bin/env python3
"""Developer convenience wrapper for the same trusted native package installer."""
import argparse
import os
from pathlib import Path


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--package', type=Path, required=True,
                        help='trusted extracted package directory (build with package_setup.py)')
    parser.add_argument('--prefix', type=Path, default=Path.home() / '.local')
    parser.add_argument('--activate', help='retained release identifier; never downgrades stores')
    parser.add_argument('--request-id')
    args = parser.parse_args()
    command = [str(args.package.absolute() / 'ntv-setup'), '--json', '--install-only',
               '--prefix', str(args.prefix.absolute())]
    for name in ('activate', 'request_id'):
        value = getattr(args, name)
        if value is not None:
            command += ['--' + name.replace('_', '-'), value]
    os.execv(command[0], command)


if __name__ == '__main__':
    main()
