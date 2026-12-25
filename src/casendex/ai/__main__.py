# Copyright 2026 Roy Woods
"""Entry point: ``python -m casendex.ai`` or ``casendex-ai`` (mcp | web | tools | hash-token)."""

from __future__ import annotations

from collections.abc import Sequence

from .adapter import build
from .cli import main as cli_main


def main(argv: Sequence[str] | None = None) -> int:
    return cli_main(build, "casendex-ai", argv)


if __name__ == "__main__":  # pragma: no cover
    raise SystemExit(main())
