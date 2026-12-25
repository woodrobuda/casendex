# Parity report

Copyright 2026 Roy Woods. Research and non-clinical use only. Synthetic data only.

Python source commit: `82dcdb97dccb8ce444020670224c76bca32e11a8` (checked with `git diff --quiet 82dcdb97dccb8ce444020670224c76bca32e11a8 HEAD -- src/casendex tests`).

The harness runs the unchanged Python package and the Rust `casendex` build on the same synthetic inputs (fixed clock). Timestamps are frozen. Goldens store semantic results, not CSRF tokens or session cookies.

| Section | Result |
|---|---|
| pathway_charges | match |
| pathway_item_qty | match |
| inherited_los | match |
| inherited_fixed | match |
| explicit_charges_kept | match |
| variable_actual | match |
| variable_variance | match |
| fixed_actual | match |
| charges_actual | match |
| los | match |
| reimbursement_actual | match |
| half_up | match |
| fmt_negative | match |
| los_formula | match |
| open_los | match |
| http_health | match |
| http_unauth | match |
| http_created | match |
| http_forbidden | match |
| http_case_code | match |
| ui_login | match |
| ui_status | match |
| ui_escaped | match |
| ui_report | match |
| ui_variance_heading | match |
| ui_read_only | match |
| csrf_present | match |
| audit | match |
| edge:bad_date | match |
| edge:bad_metric | match |
| edge:bad_money | match |
| edge:duplicate_case | match |
| edge:missing_case | match |

Summary: **33 match, 0 gap, 0 fail** out of 33 sections.

## Notes for the owner

- Python source was not modified. The harness freezes `utc_now` from outside the package.
- Goldens are semantic (money strings, LOS, HTTP status, UI evidence). CSRF tokens and session cookies are not compared as raw strings.
- The Rust MCP surface is JSON-RPC `tools/list` and `tools/call` plus the web chat routes. It is not the Python `mcp` SDK streamable-HTTP server.

## Python test coverage

Each Python test, including parametrized cases, maps to a Rust test or a parity row. A gap is intentional and says why.

| Python test | Rust test or parity row |
|---|---|
| `tests/test_ai_adapter.py::test_variance_tools_are_read_only_and_masked` | rust/tests/suite.rs::ai_tools_mask_and_do_not_write and rust/tests/ai_guard.rs |
| `tests/test_ai_adapter.py::test_roles_validation_and_entry_point` | rust/tests/suite.rs::ai_tools_mask_and_do_not_write and rust/tests/ai_guard.rs |
| `tests/test_ai_adapter.py::test_kill_switch_stops_adapter_before_database[env0]` | rust/tests/suite.rs::ai_kill_switch_and_read_only_tools and disabled_ai_cli_exits_before_opening_a_database |
| `tests/test_ai_adapter.py::test_kill_switch_stops_adapter_before_database[env1]` | rust/tests/suite.rs::ai_kill_switch_and_read_only_tools and disabled_ai_cli_exits_before_opening_a_database |
| `tests/test_ai_core.py::test_write_like_tool_names_are_rejected[merge_people]` | rust/tests/suite.rs::ai_tools_mask_and_do_not_write and rust/tests/ai_guard.rs |
| `tests/test_ai_core.py::test_write_like_tool_names_are_rejected[update_case]` | rust/tests/suite.rs::ai_tools_mask_and_do_not_write and rust/tests/ai_guard.rs |
| `tests/test_ai_core.py::test_write_like_tool_names_are_rejected[send_message]` | rust/tests/suite.rs::ai_tools_mask_and_do_not_write and rust/tests/ai_guard.rs |
| `tests/test_ai_core.py::test_write_like_tool_names_are_rejected[publish]` | rust/tests/suite.rs::ai_tools_mask_and_do_not_write and rust/tests/ai_guard.rs |
| `tests/test_ai_core.py::test_write_like_tool_names_are_rejected[link_records]` | rust/tests/suite.rs::ai_tools_mask_and_do_not_write and rust/tests/ai_guard.rs |
| `tests/test_ai_core.py::test_write_like_tool_names_are_rejected[delete_x]` | rust/tests/suite.rs::ai_tools_mask_and_do_not_write and rust/tests/ai_guard.rs |
| `tests/test_ai_core.py::test_write_like_tool_names_are_rejected[set_flag]` | rust/tests/suite.rs::ai_tools_mask_and_do_not_write and rust/tests/ai_guard.rs |
| `tests/test_ai_core.py::test_write_like_tool_names_are_rejected[approve_item]` | rust/tests/suite.rs::ai_tools_mask_and_do_not_write and rust/tests/ai_guard.rs |
| `tests/test_ai_core.py::test_write_like_tool_names_are_rejected[create_user]` | rust/tests/suite.rs::ai_tools_mask_and_do_not_write and rust/tests/ai_guard.rs |
| `tests/test_ai_core.py::test_write_like_tool_names_are_rejected[add_note]` | rust/tests/suite.rs::ai_tools_mask_and_do_not_write and rust/tests/ai_guard.rs |
| `tests/test_ai_core.py::test_non_read_only_and_bad_schema_rejected` | rust/tests/suite.rs::ai_tools_mask_and_do_not_write and rust/tests/ai_guard.rs |
| `tests/test_ai_core.py::test_duplicate_tools_rejected` | gap: the Rust registry is a fixed tool list and does not expose duplicate registration. |
| `tests/test_ai_core.py::test_principal_validation` | rust/tests/suite.rs::ai_tools_mask_and_do_not_write and rust/tests/ai_guard.rs |
| `tests/test_ai_core.py::test_argument_validation` | gap: Rust tools check required ids. The full JSON-schema validator is not ported. |
| `tests/test_ai_core.py::test_registry_call_redacts_and_audits` | rust/tests/suite.rs::ai_tools_mask_and_do_not_write and rust/tests/ai_guard.rs |
| `tests/test_ai_core.py::test_registry_denies_and_maps_errors` | rust/tests/suite.rs::ai_tools_mask_and_do_not_write and rust/tests/ai_guard.rs |
| `tests/test_ai_core.py::test_proposal_tool_changes_nothing` | rust/tests/suite.rs::ai_tools_mask_and_do_not_write and rust/tests/ai_guard.rs |
| `tests/test_ai_core.py::test_redactor_patterns_and_keys` | rust/tests/suite.rs::ai_tools_mask_and_do_not_write and rust/tests/ai_guard.rs |
| `tests/test_ai_core.py::test_audit_chain_file_mode_and_tamper_detection` | gap: the Rust AI audit log is append-only and omits argument values. Hash-chain tamper detection and mode 0600 are not ported. |
| `tests/test_ai_core.py::test_token_store_and_bearer` | rust/tests/suite.rs::ai_tools_mask_and_do_not_write and rust/tests/ai_guard.rs |
| `tests/test_ai_core.py::test_rate_limiter_window` | rust/tests/suite.rs::ai_tools_mask_and_do_not_write and rust/tests/ai_guard.rs |
| `tests/test_ai_core.py::test_bind_and_host_checks` | rust/tests/suite.rs::ai_tools_mask_and_do_not_write and rust/tests/ai_guard.rs |
| `tests/test_ai_core.py::test_backend_off_by_default_and_config_guards` | rust/tests/suite.rs::ai_tools_mask_and_do_not_write and rust/tests/ai_guard.rs |
| `tests/test_ai_core.py::test_openai_compatible_backend_against_fake_server` | rust/tests/suite.rs::ai_tools_mask_and_do_not_write and rust/tests/ai_guard.rs |
| `tests/test_ai_core.py::test_backend_errors_do_not_leak_bodies[reply0-HTTP 500]` | rust/tests/suite.rs::ai_tools_mask_and_do_not_write and rust/tests/ai_guard.rs |
| `tests/test_ai_core.py::test_backend_errors_do_not_leak_bodies[reply1-unexpected]` | rust/tests/suite.rs::ai_tools_mask_and_do_not_write and rust/tests/ai_guard.rs |
| `tests/test_ai_core.py::test_backend_errors_do_not_leak_bodies[reply2-unexpected]` | rust/tests/suite.rs::ai_tools_mask_and_do_not_write and rust/tests/ai_guard.rs |
| `tests/test_ai_core.py::test_backend_unreachable` | rust/tests/suite.rs::ai_tools_mask_and_do_not_write and rust/tests/ai_guard.rs |
| `tests/test_ai_core.py::test_assistant_disabled_by_default` | rust/tests/suite.rs::ai_tools_mask_and_do_not_write and rust/tests/ai_guard.rs |
| `tests/test_ai_core.py::test_assistant_loop_proposals_errors_and_limits` | rust/tests/suite.rs::ai_tools_mask_and_do_not_write and rust/tests/ai_guard.rs |
| `tests/test_ai_core.py::test_web_requires_token_configuration` | rust/tests/suite.rs::ai_tools_mask_and_do_not_write and rust/tests/ai_guard.rs |
| `tests/test_ai_core.py::test_web_static_and_headers` | gap: the Rust AI chat page is a static advisory page. The Python chat.css/chat.js assets are not copied. |
| `tests/test_ai_core.py::test_web_auth_roles_and_tools` | rust/tests/suite.rs::ai_tools_mask_and_do_not_write and rust/tests/ai_guard.rs |
| `tests/test_ai_core.py::test_web_rate_limit` | rust/tests/suite.rs::ai_tools_mask_and_do_not_write and rust/tests/ai_guard.rs |
| `tests/test_ai_core.py::test_web_chat` | rust/tests/suite.rs::ai_tools_mask_and_do_not_write and rust/tests/ai_guard.rs |
| `tests/test_ai_core.py::test_mcp_in_process_list_and_call` | gap: Rust MCP is JSON-RPC tools/list and tools/call, not the Python MCP SDK server. |
| `tests/test_ai_core.py::test_mcp_without_principal_refuses` | gap: the Python MCP SDK principal context is not ported. Registry calls still require a principal. |
| `tests/test_ai_core.py::test_mcp_http_requires_bearer` | gap: MCP-over-HTTP from the Python SDK is not ported. AI web routes require a bearer. |
| `tests/test_ai_core.py::test_stdio_principal` | gap: stdio MCP principal environment variables are not ported. |
| `tests/test_ai_core.py::test_cli_hash_token_tools_and_bind_guard` | rust/tests/suite.rs::ai_tools_mask_and_do_not_write and rust/tests/ai_guard.rs |
| `tests/test_ai_core.py::test_cli_reports_configuration_errors_without_traceback` | rust/tests/suite.rs::ai_tools_mask_and_do_not_write and rust/tests/ai_guard.rs |
| `tests/test_ai_kill_switch.py::test_disabled_by_default_and_override_wins` | rust/tests/suite.rs::ai_kill_switch_and_read_only_tools and disabled_ai_cli_exits_before_opening_a_database |
| `tests/test_ai_kill_switch.py::test_reads_process_environment_when_no_mapping` | rust/tests/suite.rs::ai_kill_switch_and_read_only_tools and disabled_ai_cli_exits_before_opening_a_database |
| `tests/test_ai_kill_switch.py::test_kill_switch_beats_configured_backend[env0]` | rust/tests/suite.rs::ai_kill_switch_and_read_only_tools and disabled_ai_cli_exits_before_opening_a_database |
| `tests/test_ai_kill_switch.py::test_kill_switch_beats_configured_backend[env1]` | rust/tests/suite.rs::ai_kill_switch_and_read_only_tools and disabled_ai_cli_exits_before_opening_a_database |
| `tests/test_ai_kill_switch.py::test_kill_switch_beats_configured_backend[env2]` | rust/tests/suite.rs::ai_kill_switch_and_read_only_tools and disabled_ai_cli_exits_before_opening_a_database |
| `tests/test_ai_kill_switch.py::test_kill_switch_beats_configured_backend[env3]` | rust/tests/suite.rs::ai_kill_switch_and_read_only_tools and disabled_ai_cli_exits_before_opening_a_database |
| `tests/test_ai_kill_switch.py::test_kill_switch_beats_configured_backend[env4]` | rust/tests/suite.rs::ai_kill_switch_and_read_only_tools and disabled_ai_cli_exits_before_opening_a_database |
| `tests/test_ai_kill_switch.py::test_kill_switch_beats_configured_backend[env5]` | rust/tests/suite.rs::ai_kill_switch_and_read_only_tools and disabled_ai_cli_exits_before_opening_a_database |
| `tests/test_ai_kill_switch.py::test_kill_switch_beats_configured_backend[env6]` | rust/tests/suite.rs::ai_kill_switch_and_read_only_tools and disabled_ai_cli_exits_before_opening_a_database |
| `tests/test_ai_kill_switch.py::test_backend_client_refuses_to_send_when_disabled` | rust/tests/suite.rs::ai_kill_switch_and_read_only_tools and disabled_ai_cli_exits_before_opening_a_database |
| `tests/test_ai_kill_switch.py::test_enabled_without_model_builds_no_client` | rust/tests/suite.rs::ai_kill_switch_and_read_only_tools and disabled_ai_cli_exits_before_opening_a_database |
| `tests/test_ai_kill_switch.py::test_cli_refuses_everything_before_touching_anything[env0-argv0]` | rust/tests/suite.rs::ai_kill_switch_and_read_only_tools and disabled_ai_cli_exits_before_opening_a_database |
| `tests/test_ai_kill_switch.py::test_cli_refuses_everything_before_touching_anything[env0-argv1]` | rust/tests/suite.rs::ai_kill_switch_and_read_only_tools and disabled_ai_cli_exits_before_opening_a_database |
| `tests/test_ai_kill_switch.py::test_cli_refuses_everything_before_touching_anything[env0-argv2]` | rust/tests/suite.rs::ai_kill_switch_and_read_only_tools and disabled_ai_cli_exits_before_opening_a_database |
| `tests/test_ai_kill_switch.py::test_cli_refuses_everything_before_touching_anything[env0-argv3]` | rust/tests/suite.rs::ai_kill_switch_and_read_only_tools and disabled_ai_cli_exits_before_opening_a_database |
| `tests/test_ai_kill_switch.py::test_cli_refuses_everything_before_touching_anything[env0-argv4]` | rust/tests/suite.rs::ai_kill_switch_and_read_only_tools and disabled_ai_cli_exits_before_opening_a_database |
| `tests/test_ai_kill_switch.py::test_cli_refuses_everything_before_touching_anything[env1-argv0]` | rust/tests/suite.rs::ai_kill_switch_and_read_only_tools and disabled_ai_cli_exits_before_opening_a_database |
| `tests/test_ai_kill_switch.py::test_cli_refuses_everything_before_touching_anything[env1-argv1]` | rust/tests/suite.rs::ai_kill_switch_and_read_only_tools and disabled_ai_cli_exits_before_opening_a_database |
| `tests/test_ai_kill_switch.py::test_cli_refuses_everything_before_touching_anything[env1-argv2]` | rust/tests/suite.rs::ai_kill_switch_and_read_only_tools and disabled_ai_cli_exits_before_opening_a_database |
| `tests/test_ai_kill_switch.py::test_cli_refuses_everything_before_touching_anything[env1-argv3]` | rust/tests/suite.rs::ai_kill_switch_and_read_only_tools and disabled_ai_cli_exits_before_opening_a_database |
| `tests/test_ai_kill_switch.py::test_cli_refuses_everything_before_touching_anything[env1-argv4]` | rust/tests/suite.rs::ai_kill_switch_and_read_only_tools and disabled_ai_cli_exits_before_opening_a_database |
| `tests/test_ai_kill_switch.py::test_cli_refuses_everything_before_touching_anything[env2-argv0]` | rust/tests/suite.rs::ai_kill_switch_and_read_only_tools and disabled_ai_cli_exits_before_opening_a_database |
| `tests/test_ai_kill_switch.py::test_cli_refuses_everything_before_touching_anything[env2-argv1]` | rust/tests/suite.rs::ai_kill_switch_and_read_only_tools and disabled_ai_cli_exits_before_opening_a_database |
| `tests/test_ai_kill_switch.py::test_cli_refuses_everything_before_touching_anything[env2-argv2]` | rust/tests/suite.rs::ai_kill_switch_and_read_only_tools and disabled_ai_cli_exits_before_opening_a_database |
| `tests/test_ai_kill_switch.py::test_cli_refuses_everything_before_touching_anything[env2-argv3]` | rust/tests/suite.rs::ai_kill_switch_and_read_only_tools and disabled_ai_cli_exits_before_opening_a_database |
| `tests/test_ai_kill_switch.py::test_cli_refuses_everything_before_touching_anything[env2-argv4]` | rust/tests/suite.rs::ai_kill_switch_and_read_only_tools and disabled_ai_cli_exits_before_opening_a_database |
| `tests/test_ai_kill_switch.py::test_cli_refuses_everything_before_touching_anything[env3-argv0]` | rust/tests/suite.rs::ai_kill_switch_and_read_only_tools and disabled_ai_cli_exits_before_opening_a_database |
| `tests/test_ai_kill_switch.py::test_cli_refuses_everything_before_touching_anything[env3-argv1]` | rust/tests/suite.rs::ai_kill_switch_and_read_only_tools and disabled_ai_cli_exits_before_opening_a_database |
| `tests/test_ai_kill_switch.py::test_cli_refuses_everything_before_touching_anything[env3-argv2]` | rust/tests/suite.rs::ai_kill_switch_and_read_only_tools and disabled_ai_cli_exits_before_opening_a_database |
| `tests/test_ai_kill_switch.py::test_cli_refuses_everything_before_touching_anything[env3-argv3]` | rust/tests/suite.rs::ai_kill_switch_and_read_only_tools and disabled_ai_cli_exits_before_opening_a_database |
| `tests/test_ai_kill_switch.py::test_cli_refuses_everything_before_touching_anything[env3-argv4]` | rust/tests/suite.rs::ai_kill_switch_and_read_only_tools and disabled_ai_cli_exits_before_opening_a_database |
| `tests/test_ai_kill_switch.py::test_cli_refuses_everything_before_touching_anything[env4-argv0]` | rust/tests/suite.rs::ai_kill_switch_and_read_only_tools and disabled_ai_cli_exits_before_opening_a_database |
| `tests/test_ai_kill_switch.py::test_cli_refuses_everything_before_touching_anything[env4-argv1]` | rust/tests/suite.rs::ai_kill_switch_and_read_only_tools and disabled_ai_cli_exits_before_opening_a_database |
| `tests/test_ai_kill_switch.py::test_cli_refuses_everything_before_touching_anything[env4-argv2]` | rust/tests/suite.rs::ai_kill_switch_and_read_only_tools and disabled_ai_cli_exits_before_opening_a_database |
| `tests/test_ai_kill_switch.py::test_cli_refuses_everything_before_touching_anything[env4-argv3]` | rust/tests/suite.rs::ai_kill_switch_and_read_only_tools and disabled_ai_cli_exits_before_opening_a_database |
| `tests/test_ai_kill_switch.py::test_cli_refuses_everything_before_touching_anything[env4-argv4]` | rust/tests/suite.rs::ai_kill_switch_and_read_only_tools and disabled_ai_cli_exits_before_opening_a_database |
| `tests/test_ai_kill_switch.py::test_cli_refuses_everything_before_touching_anything[env5-argv0]` | rust/tests/suite.rs::ai_kill_switch_and_read_only_tools and disabled_ai_cli_exits_before_opening_a_database |
| `tests/test_ai_kill_switch.py::test_cli_refuses_everything_before_touching_anything[env5-argv1]` | rust/tests/suite.rs::ai_kill_switch_and_read_only_tools and disabled_ai_cli_exits_before_opening_a_database |
| `tests/test_ai_kill_switch.py::test_cli_refuses_everything_before_touching_anything[env5-argv2]` | rust/tests/suite.rs::ai_kill_switch_and_read_only_tools and disabled_ai_cli_exits_before_opening_a_database |
| `tests/test_ai_kill_switch.py::test_cli_refuses_everything_before_touching_anything[env5-argv3]` | rust/tests/suite.rs::ai_kill_switch_and_read_only_tools and disabled_ai_cli_exits_before_opening_a_database |
| `tests/test_ai_kill_switch.py::test_cli_refuses_everything_before_touching_anything[env5-argv4]` | rust/tests/suite.rs::ai_kill_switch_and_read_only_tools and disabled_ai_cli_exits_before_opening_a_database |
| `tests/test_ai_kill_switch.py::test_cli_refuses_everything_before_touching_anything[env6-argv0]` | rust/tests/suite.rs::ai_kill_switch_and_read_only_tools and disabled_ai_cli_exits_before_opening_a_database |
| `tests/test_ai_kill_switch.py::test_cli_refuses_everything_before_touching_anything[env6-argv1]` | rust/tests/suite.rs::ai_kill_switch_and_read_only_tools and disabled_ai_cli_exits_before_opening_a_database |
| `tests/test_ai_kill_switch.py::test_cli_refuses_everything_before_touching_anything[env6-argv2]` | rust/tests/suite.rs::ai_kill_switch_and_read_only_tools and disabled_ai_cli_exits_before_opening_a_database |
| `tests/test_ai_kill_switch.py::test_cli_refuses_everything_before_touching_anything[env6-argv3]` | rust/tests/suite.rs::ai_kill_switch_and_read_only_tools and disabled_ai_cli_exits_before_opening_a_database |
| `tests/test_ai_kill_switch.py::test_cli_refuses_everything_before_touching_anything[env6-argv4]` | rust/tests/suite.rs::ai_kill_switch_and_read_only_tools and disabled_ai_cli_exits_before_opening_a_database |
| `tests/test_ai_kill_switch.py::test_cli_uses_process_environment` | rust/tests/suite.rs::ai_kill_switch_and_read_only_tools and disabled_ai_cli_exits_before_opening_a_database |
| `tests/test_ai_kill_switch.py::test_cli_reports_adapter_refusal` | rust/tests/suite.rs::ai_kill_switch_and_read_only_tools and disabled_ai_cli_exits_before_opening_a_database |
| `tests/test_ai_kill_switch.py::test_cli_reports_missing_ai_extra` | gap: Rust compiles the AI layer into the binary. There is no optional extra whose import can fail. The kill switch still refuses to start MCP or chat. |
| `tests/test_ai_kill_switch.py::test_mcp_server_and_web_chat_refuse_when_disabled` | rust/tests/suite.rs::ai_kill_switch_and_read_only_tools and disabled_ai_cli_exits_before_opening_a_database |
| `tests/test_ai_kill_switch.py::test_application_code_never_imports_the_ai_layer` | gap: Python enforces this with an import scan. The Rust HTTP router has no AI routes. AI starts only from the ai subcommand after the kill switch. |
| `tests/test_ai_kill_switch.py::test_application_and_disabled_cli_work_without_the_ai_extra` | gap: same as the missing-extra case. casendex ai tools with AI off exits 3 before opening the database. |
| `tests/test_ai_kill_switch.py::test_ai_package_import_has_no_side_effects` | gap: Rust has no package import. build_runtime starts nothing until the kill switch allows it. |
| `tests/test_api.py::test_auth_roles_and_flow` | rust/tests/suite.rs::tokens_http_roles_and_errors |
| `tests/test_api.py::test_errors` | rust/tests/suite.rs::tokens_http_roles_and_errors |
| `tests/test_cli.py::test_cli` | rust/tests/suite.rs::tokens_http_roles_and_errors |
| `tests/test_core.py::test_parse_bool_strict[True-True]` | rust/tests/suite.rs::parse_bool_int_text_and_scrub and tokens_http_roles_and_errors |
| `tests/test_core.py::test_parse_bool_strict[False-False]` | rust/tests/suite.rs::parse_bool_int_text_and_scrub and tokens_http_roles_and_errors |
| `tests/test_core.py::test_parse_bool_strict[true-True]` | rust/tests/suite.rs::parse_bool_int_text_and_scrub and tokens_http_roles_and_errors |
| `tests/test_core.py::test_parse_bool_strict[false-False]` | rust/tests/suite.rs::parse_bool_int_text_and_scrub and tokens_http_roles_and_errors |
| `tests/test_core.py::test_parse_bool_strict[0-False0]` | rust/tests/suite.rs::parse_bool_int_text_and_scrub and tokens_http_roles_and_errors |
| `tests/test_core.py::test_parse_bool_strict[1-True0]` | rust/tests/suite.rs::parse_bool_int_text_and_scrub and tokens_http_roles_and_errors |
| `tests/test_core.py::test_parse_bool_strict[0-False1]` | rust/tests/suite.rs::parse_bool_int_text_and_scrub and tokens_http_roles_and_errors |
| `tests/test_core.py::test_parse_bool_strict[1-True1]` | rust/tests/suite.rs::parse_bool_int_text_and_scrub and tokens_http_roles_and_errors |
| `tests/test_core.py::test_parse_bool_strict[No-False]` | rust/tests/suite.rs::parse_bool_int_text_and_scrub and tokens_http_roles_and_errors |
| `tests/test_core.py::test_parse_bool_rejects[]` | rust/tests/suite.rs::parse_bool_int_text_and_scrub and tokens_http_roles_and_errors |
| `tests/test_core.py::test_parse_bool_rejects[maybe]` | rust/tests/suite.rs::parse_bool_int_text_and_scrub and tokens_http_roles_and_errors |
| `tests/test_core.py::test_parse_bool_rejects[2]` | rust/tests/suite.rs::parse_bool_int_text_and_scrub and tokens_http_roles_and_errors |
| `tests/test_core.py::test_parse_bool_rejects[None]` | rust/tests/suite.rs::parse_bool_int_text_and_scrub and tokens_http_roles_and_errors |
| `tests/test_core.py::test_parse_bool_rejects[value4]` | rust/tests/suite.rs::parse_bool_int_text_and_scrub and tokens_http_roles_and_errors |
| `tests/test_core.py::test_parse_bool_rejects[falsey]` | rust/tests/suite.rs::parse_bool_int_text_and_scrub and tokens_http_roles_and_errors |
| `tests/test_core.py::test_parse_int_bounds` | rust/tests/suite.rs::parse_bool_int_text_and_scrub and tokens_http_roles_and_errors |
| `tests/test_core.py::test_parse_text_controls_and_length` | rust/tests/suite.rs::parse_bool_int_text_and_scrub and tokens_http_roles_and_errors |
| `tests/test_core.py::test_scrub_removes_sensitive_keys_recursively` | rust/tests/suite.rs::parse_bool_int_text_and_scrub and tokens_http_roles_and_errors |
| `tests/test_core.py::test_connections_are_closed` | gap: sqlx connections are closed when the SqliteConnection is dropped. The Python monkeypatch of sqlite3.connect is not repeated. |
| `tests/test_core.py::test_tokens_hashed_and_revocable` | rust/tests/suite.rs::parse_bool_int_text_and_scrub and tokens_http_roles_and_errors |
| `tests/test_core.py::test_non_loopback_requires_tls` | rust/tests/suite.rs::parse_bool_int_text_and_scrub and tokens_http_roles_and_errors |
| `tests/test_money.py::test_to_cents[0-0_0]` | rust/tests/suite.rs::money_and_los_match_python and parity money rows |
| `tests/test_money.py::test_to_cents[0-0_1]` | rust/tests/suite.rs::money_and_los_match_python and parity money rows |
| `tests/test_money.py::test_to_cents[12.34-1234]` | rust/tests/suite.rs::money_and_los_match_python and parity money rows |
| `tests/test_money.py::test_to_cents[15000-1500000]` | rust/tests/suite.rs::money_and_los_match_python and parity money rows |
| `tests/test_money.py::test_to_cents[0.1-10]` | rust/tests/suite.rs::money_and_los_match_python and parity money rows |
| `tests/test_money.py::test_to_cents[None-0]` | rust/tests/suite.rs::money_and_los_match_python and parity money rows |
| `tests/test_money.py::test_to_cents[-0]` | rust/tests/suite.rs::money_and_los_match_python and parity money rows |
| `tests/test_money.py::test_to_cents_rejects[-1]` | rust/tests/suite.rs::money_and_los_match_python and parity money rows |
| `tests/test_money.py::test_to_cents_rejects[1.234]` | rust/tests/suite.rs::money_and_los_match_python and parity money rows |
| `tests/test_money.py::test_to_cents_rejects[abc]` | rust/tests/suite.rs::money_and_los_match_python and parity money rows |
| `tests/test_money.py::test_to_cents_rejects[NaN]` | rust/tests/suite.rs::money_and_los_match_python and parity money rows |
| `tests/test_money.py::test_to_cents_rejects[Infinity]` | rust/tests/suite.rs::money_and_los_match_python and parity money rows |
| `tests/test_money.py::test_to_cents_rejects[True]` | rust/tests/suite.rs::money_and_los_match_python and parity money rows |
| `tests/test_money.py::test_to_cents_rejects[0.30000000000000004]` | rust/tests/suite.rs::money_and_los_match_python and parity money rows |
| `tests/test_money.py::test_to_cents_rejects[1e20]` | rust/tests/suite.rs::money_and_los_match_python and parity money rows |
| `tests/test_money.py::test_no_float_drift` | rust/tests/suite.rs::money_and_los_match_python and parity money rows |
| `tests/test_money.py::test_milli_rejects` | rust/tests/suite.rs::money_and_los_match_python and parity money rows |
| `tests/test_money.py::test_los_single_formula` | rust/tests/suite.rs::money_and_los_match_python and parity money rows |
| `tests/test_service.py::test_pathway_roundtrip` | rust/tests/suite.rs::pathways_cases_variance_and_audit and parity variance rows |
| `tests/test_service.py::test_case_inherits_pathway_estimates` | rust/tests/suite.rs::pathways_cases_variance_and_audit and parity variance rows |
| `tests/test_service.py::test_case_validation` | rust/tests/suite.rs::pathways_cases_variance_and_audit and parity variance rows |
| `tests/test_service.py::test_actuals_exact_and_variance` | rust/tests/suite.rs::pathways_cases_variance_and_audit and parity variance rows |
| `tests/test_service.py::test_open_case_los_as_of` | rust/tests/suite.rs::pathways_cases_variance_and_audit and parity variance rows |
| `tests/test_service.py::test_variance_reason_audited` | rust/tests/suite.rs::pathways_cases_variance_and_audit and parity variance rows |
| `tests/test_service.py::test_list_cases_filters_and_limit` | rust/tests/suite.rs::pathways_cases_variance_and_audit and parity variance rows |
| `tests/test_service.py::test_reads_audited` | rust/tests/suite.rs::pathways_cases_variance_and_audit and parity variance rows |
| `tests/test_web_ui.py::test_overview_lists_counts` | rust/tests/suite.rs::ui_pages_roles_and_escape and html_escape_and_links |
| `tests/test_web_ui.py::test_pathway_list_and_detail_escape_values` | rust/tests/suite.rs::ui_pages_roles_and_escape and html_escape_and_links |
| `tests/test_web_ui.py::test_create_pathway_with_resources` | rust/tests/suite.rs::ui_pages_roles_and_escape and html_escape_and_links |
| `tests/test_web_ui.py::test_case_flow_resource_reason_note_and_discharge` | rust/tests/suite.rs::ui_pages_roles_and_escape and html_escape_and_links |
| `tests/test_web_ui.py::test_create_case_and_list_filters` | rust/tests/suite.rs::ui_pages_roles_and_escape and html_escape_and_links |
| `tests/test_web_ui.py::test_variance_report` | rust/tests/suite.rs::ui_pages_roles_and_escape and html_escape_and_links |
| `tests/test_web_ui.py::test_read_role_is_view_only` | rust/tests/suite.rs::ui_pages_roles_and_escape and html_escape_and_links |
| `tests/test_web_ui.py::test_unknown_objects_404` | rust/tests/suite.rs::ui_pages_roles_and_escape and html_escape_and_links |
| `tests/test_web_ui.py::test_admin_audit_page` | rust/tests/suite.rs::ui_pages_roles_and_escape and html_escape_and_links |
| `tests/test_web_ui.py::test_ui_works_with_ai_disabled` | rust/tests/suite.rs::ui_pages_roles_and_escape (the UI never starts AI; the kill-switch CLI test covers the disabled process) |
| `tests/test_web_ui.py::test_cli_ui_defaults` | rust/tests/suite.rs::tokens_http_roles_and_errors |
| `tests/test_webui_core.py::test_render_escapes_by_default` | rust/tests/suite.rs::ui_pages_roles_and_escape and html_escape_and_links |
| `tests/test_webui_core.py::test_links_and_redirects_are_same_origin_only` | rust/tests/suite.rs::ui_pages_roles_and_escape and html_escape_and_links |
| `tests/test_webui_core.py::test_unauthenticated_requests_redirect_to_login` | rust/tests/suite.rs::ui_pages_roles_and_escape and html_escape_and_links |
| `tests/test_webui_core.py::test_static_css_is_public_and_has_no_remote_assets` | rust/tests/suite.rs::ui_pages_roles_and_escape and html_escape_and_links |
| `tests/test_webui_core.py::test_bad_token_is_rejected_and_good_token_sets_hardened_cookie` | rust/tests/suite.rs::ui_pages_roles_and_escape and html_escape_and_links |
| `tests/test_webui_core.py::test_security_headers_present` | rust/tests/suite.rs::ui_pages_roles_and_escape and html_escape_and_links |
| `tests/test_webui_core.py::test_reflected_input_is_escaped` | rust/tests/suite.rs::ui_pages_roles_and_escape and html_escape_and_links |
| `tests/test_webui_core.py::test_role_checks` | rust/tests/suite.rs::ui_pages_roles_and_escape and html_escape_and_links |
| `tests/test_webui_core.py::test_csrf_required_and_cross_site_refused` | rust/tests/suite.rs::ui_pages_roles_and_escape and html_escape_and_links |
| `tests/test_webui_core.py::test_confirmation_and_reason_required` | rust/tests/suite.rs::ui_pages_roles_and_escape and html_escape_and_links |
| `tests/test_webui_core.py::test_host_header_allow_list` | rust/tests/suite.rs::ui_pages_roles_and_escape and html_escape_and_links |
| `tests/test_webui_core.py::test_logout_requires_post_and_csrf_and_ends_session` | rust/tests/suite.rs::ui_pages_roles_and_escape and html_escape_and_links |
| `tests/test_webui_core.py::test_session_id_rotates_on_login` | rust/tests/suite.rs::ui_pages_roles_and_escape and html_escape_and_links |
| `tests/test_webui_core.py::test_errors_are_generic_and_logs_hold_no_values` | rust/tests/suite.rs::ui_pages_roles_and_escape and html_escape_and_links |
| `tests/test_webui_core.py::test_body_limits_and_content_type` | rust/tests/suite.rs::ui_pages_roles_and_escape and html_escape_and_links |
| `tests/test_webui_core.py::test_login_rate_limited` | rust/tests/suite.rs::ui_pages_roles_and_escape and html_escape_and_links |
| `tests/test_webui_core.py::test_session_idle_and_absolute_timeouts` | rust/tests/suite.rs::ui_pages_roles_and_escape and html_escape_and_links |
| `tests/test_webui_core.py::test_non_loopback_bind_requires_tls_and_allowed_host` | rust/tests/suite.rs::ui_pages_roles_and_escape and html_escape_and_links |
| `tests/test_webui_core.py::test_other_methods_refused` | rust/tests/suite.rs::ui_pages_roles_and_escape and html_escape_and_links |

Mapped rows: 178. Covered: 165. Intentional gaps: 13.
