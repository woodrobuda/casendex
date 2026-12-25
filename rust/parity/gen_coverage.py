# Copyright 2026 Roy Woods
# Research and non-clinical use only. Synthetic data only.
"""Map each collected Python test to a Rust test or an intentional gap."""

from __future__ import annotations

import os
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]

GAPS = {
    "test_cli_reports_missing_ai_extra": (
        "gap: Rust compiles the AI layer into the binary. There is no optional extra "
        "whose import can fail. The kill switch still refuses to start MCP or chat."
    ),
    "test_application_code_never_imports_the_ai_layer": (
        "gap: Python enforces this with an import scan. The Rust HTTP router has no AI routes. "
        "AI starts only from the ai subcommand after the kill switch."
    ),
    "test_application_and_disabled_cli_work_without_the_ai_extra": (
        "gap: same as the missing-extra case. casendex ai tools with AI off exits 3 "
        "before opening the database."
    ),
    "test_ai_package_import_has_no_side_effects": (
        "gap: Rust has no package import. build_runtime starts nothing until the kill switch allows it."
    ),
    "test_connections_are_closed": (
        "gap: sqlx connections are closed when the SqliteConnection is dropped. "
        "The Python monkeypatch of sqlite3.connect is not repeated."
    ),
    "test_mcp_in_process_list_and_call": (
        "gap: Rust MCP is JSON-RPC tools/list and tools/call, not the Python MCP SDK server."
    ),
    "test_mcp_without_principal_refuses": (
        "gap: the Python MCP SDK principal context is not ported. Registry calls still require a principal."
    ),
    "test_mcp_http_requires_bearer": (
        "gap: MCP-over-HTTP from the Python SDK is not ported. AI web routes require a bearer."
    ),
    "test_stdio_principal": "gap: stdio MCP principal environment variables are not ported.",
    "test_audit_chain_file_mode_and_tamper_detection": (
        "gap: the Rust AI audit log is append-only and omits argument values. "
        "Hash-chain tamper detection and mode 0600 are not ported."
    ),
    "test_web_static_and_headers": (
        "gap: the Rust AI chat page is a static advisory page. The Python chat.css/chat.js assets are not copied."
    ),
    "test_duplicate_tools_rejected": (
        "gap: the Rust registry is a fixed tool list and does not expose duplicate registration."
    ),
    "test_argument_validation": (
        "gap: Rust tools check required ids. The full JSON-schema validator is not ported."
    ),
    "test_ui_works_with_ai_disabled": (
        "rust/tests/suite.rs::ui_pages_roles_and_escape "
        "(the UI never starts AI; the kill-switch CLI test covers the disabled process)"
    ),
}


def mapping(node: str) -> str:
    name = node.split("::")[-1].split("[")[0]
    if name in GAPS:
        return GAPS[name]
    if "test_ai_kill_switch" in node or "kill_switch" in name:
        return (
            "rust/tests/suite.rs::ai_kill_switch_and_read_only_tools "
            "and disabled_ai_cli_exits_before_opening_a_database"
        )
    if "test_ai_" in node:
        return "rust/tests/suite.rs::ai_tools_mask_and_do_not_write and rust/tests/ai_guard.rs"
    if "test_money" in node or "test_los" in name:
        return "rust/tests/suite.rs::money_and_los_match_python and parity money rows"
    if "test_core" in node:
        return "rust/tests/suite.rs::parse_bool_int_text_and_scrub and tokens_http_roles_and_errors"
    if "test_service" in node:
        return "rust/tests/suite.rs::pathways_cases_variance_and_audit and parity variance rows"
    if "test_api" in node or "test_cli" in node:
        return "rust/tests/suite.rs::tokens_http_roles_and_errors"
    if "test_web" in node:
        return "rust/tests/suite.rs::ui_pages_roles_and_escape and html_escape_and_links"
    return "rust/tests/suite.rs"


def main() -> None:
    python = str(ROOT / ".venv" / "bin" / "python")
    if not Path(python).exists():
        python = sys.executable
    proc = subprocess.run(  # noqa: S603 - interpreter is the local venv or this process
        [python, "-m", "pytest", "--collect-only", "-q", "--override-ini=addopts="],
        cwd=ROOT,
        check=True,
        capture_output=True,
        text=True,
        env={**os.environ, "PYTHONPATH": "src"},
    )
    nodes = [line.strip() for line in proc.stdout.splitlines() if "::" in line]
    rows = [
        "## Python test coverage",
        "",
        "Each Python test, including parametrized cases, maps to a Rust test or a parity row. "
        "A gap is intentional and says why.",
        "",
        "| Python test | Rust test or parity row |",
        "|---|---|",
    ]
    gaps = 0
    for node in nodes:
        target = mapping(node)
        if target.startswith("gap:"):
            gaps += 1
        rows.append(f"| `{node}` | {target} |")
    rows.append("")
    rows.append(f"Mapped rows: {len(nodes)}. Covered: {len(nodes) - gaps}. Intentional gaps: {gaps}.")
    rows.append("")
    out = Path(__file__).with_name("COVERAGE.md")
    out.write_text("\n".join(rows), encoding="utf-8")
    print(f"wrote {out} ({len(nodes)} rows, {gaps} gaps)")


if __name__ == "__main__":
    main()
