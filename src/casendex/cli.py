"""Command-line entry point: ``casendex <command>``."""
from __future__ import annotations

import argparse
import os
import sys

from .api import Handler
from .core import BadRequest, add_common_arguments, run_common
from .service import RCM
from .web import DEFAULT_UI_PORT, create_ui
from .webui import add_ui_arguments, serve_ui


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(prog="casendex", description="Resource case management (research use only)")
    parser.add_argument("--database", default=os.environ.get("CASENDEX_DATABASE", "casendex.sqlite3"))
    sub = parser.add_subparsers(dest="command", required=True)
    add_common_arguments(sub, 8081)
    ui_parser = sub.add_parser("ui", help="run the web console (loopback by default; see docs/WEB_UI.md)")
    add_ui_arguments(ui_parser, DEFAULT_UI_PORT)
    return parser


def main(argv: list[str] | None = None) -> int:
    args = build_parser().parse_args(argv)
    try:
        if args.command == "ui":
            serve_ui(create_ui(RCM(args.database)), args, "Casendex")
            return 0
        run_common(args, RCM(args.database), Handler, "Casendex")
    except (BadRequest, LookupError, ValueError, OSError) as exc:
        print(f"error: {exc}", file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":  # pragma: no cover
    raise SystemExit(main())
