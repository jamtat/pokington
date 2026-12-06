# Zellij artwork implementation plan

## Continuation prompt

```text
Use $jamtat-work to continue the Zellij artwork workaround using docs/20261206-zellij-art-plan.md and the intended stage log docs/20261206-zellij-art-log.md (create it when implementation preparation starts).

Read applicable instructions, the design, source and any existing stage log. If scope is unspecified, recommend the next incomplete task. Honour recorded decisions and scoped approvals. Resolve outstanding material questions and missing branch/publication choices before dependent actions. Implement in the primary session without delegation. No review agent may start without fresh approval for that specific review. Never use gpt-6.2-sol or gpt-6.2-astra for delegation. Present a concrete commit subject and file/change table and obtain explicit approval before committing; obtain separate publication approval. Do not import grants from historical runs. Record checks and evidence gaps, pause at the stage boundary, and offer an independent review. Do not mark visual acceptance complete based on simulated tests.
```

Date: 2026-12-06. Status: artwork implementation and visual acceptance complete on `btat-zellij-art`. The user's setup follow-up adds a declarative minimum version in `.config/nextest.toml` and clarifies the existing install command; Nextest is installed for local hook execution. The approved delivery commit, normal hooks, branch push and PR remain to execute. No merge is authorized. See the [run log](20261206-zellij-art-log.md). This plan alone grants no permissions.

## Sources and scope

The [design](20261206-zellij-art-design.md) records the accepted outcome and upstream evidence. User instructions take precedence; the [brief](brief.md#art) defines behavior outside this change. Add standard Kitty placement automatically inside Zellij, including explicit Kitty mode, while retaining Picker capability/cell detection and text fallback. No new CLI flag, dependency upgrade, Zellij configuration change, general feature-query implementation or upstream patch is planned.

## Reuse and dependencies

| Capability | Existing location | Boundary |
| --- | --- | --- |
| Terminal checks and protocol detection | `src/inline_image.rs`, `src/command.rs` | Reuse Picker and stream checks. Detect Zellij from presence of `ZELLIJ`, keeping environment access at an explicit boundary so tests need no process-wide mutation. |
| Pixel crop, sizing, padding and output recovery | `src/art.rs`, `src/inline_image.rs` | Share preparation with existing encoders. Add direct standard Kitty transmission and placement with bounded chunks, quiet responses, independent image identities and deliberate cursor movement. |
| Regression fixtures | `tests/inline_image.rs`, `tests/command.rs` | Reuse synthetic images and PTYs to validate selection and payloads. Make test environments independent of inherited `ZELLIJ`. |
| User contract | `README.md`, `docs/20261107-artwork-usage.md`, `docs/brief.md` | Describe the automatic workaround, prerequisites, limitations and upstream status, dated where appropriate. Preserve historical accounts. |

First prove the direct placement output and cursor behavior with the existing sizing pipeline; then integrate selection and docs. No real Zellij executable is currently available in the agent shell. Ben owns real-pane visual acceptance after an agent-built binary is available. Check fitted, numeric and original sizes, consecutive images, prompt position and persistence in scrollback. Source inspection is evidence of incompatibility, not a local runtime reproduction.

## Stage sequence

<a id="s01-t00"></a>
### S01 — Crabrawler: restore native Zellij artwork

Prerequisites: accepted design and approval of the implementation stage. Work remains local and uncommitted until a separate concrete commit proposal is approved.

<a id="s01-t01"></a>
#### S01.T01 — Phantump: implement and document standard Kitty placement

- Implement the bounded renderer and automatic Zellij selection in the primary session. Preserve the normal Kitty Unicode renderer outside Zellij, and Sixel/iTerm2 behavior everywhere. Preserve explicit protocol selection even when detection yields Halfblocks.
- Verify multi-chunk payload reconstruction, alpha and source-pixel preservation, fit/numeric/original sizing, quiet transmissions, absence of `U=1` and placeholder text, independent image identity, cursor/prompt placement and partial-write cleanup. Test Zellij and non-Zellij selection, explicit Kitty override, pipeline restrictions and existing text fallback.
- Update README, artwork usage and brief with the mechanism, `ZELLIJ=0` detection, need for host Kitty support, environment limitations and links to the still-pending upstream fix. Record actual evidence and deviations in the separate stage log.
- User-requested setup follow-up: declare `nextest-version = "0.9.151"` in `.config/nextest.toml`, keep the existing pinned `cargo install-nextest` alias and CI version, and clarify that installation is required for commit hooks. Keep README Zellij documentation to one linked sentence; detailed compatibility information stays in the usage document.
- Run focused command/image tests, `cargo fmt --check`, `cargo check --all-targets --all-features --locked`, `cargo clippy --all-targets --all-features --locked -- -D warnings`, `cargo test --all-targets --all-features --locked --no-fail-fast` and `git diff --check`.
- After local checks, provide exact commands for Ben's real-pane visual check. Do not install a binary or change terminal settings persistently without authorization. Missing visual evidence remains an incomplete acceptance item.

Stage exit: automated checks pass, documentation matches emitted behavior, and Ben confirms rendering/prompt/scrollback in Zellij 0.46.0. Pause and offer one independent `gpt-6.1-sol` reviewer at `high` effort for rendering correctness, Rust simplification and evidence/documentation; launching it requires explicit approval for that review. Present the concrete commit proposal separately. Stage completion requires the approved stage commit; publication is separately authorized.

## Requirement-to-acceptance mapping

| Requirement | Task | Required evidence |
| --- | --- | --- |
| Native artwork inside Zellij | S01.T01 | Standard placement payload tests and Ben's real-pane confirmation. |
| Automatic detection without configuration | S01.T01 | `ZELLIJ` presence, including value `0`, selects direct placement only for Kitty. Missing `ZELLIJ` retains normal behavior. |
| Existing behavior remains valid | S01.T01 | Original encoder, sizing, text fallback, explicit override, stream-check and cleanup regressions pass. |
| Workaround documented | S01.T01 | README/usage/brief explain mechanism, limitations and upstream status with dated evidence. |

## Tracking

Primary session performs implementation with its current model; no agent delegation is authorized. The optional review recommendation uses `gpt-6.1-sol` at `high` effort because protocol bytes, image geometry and cursor behavior need close inspection; it is not an approved or completed check.

| ID | Done | Stage or task | Implementation | Review | Rationale | User input | Comments |
| --- | --- | --- | --- | --- | --- | --- | --- |
| [S01.T00](#s01-t00) |  | Crabrawler — stage completion | — | Offered 1 × `gpt-6.1-sol`, `high`; not requested or run | Check combined evidence and docs |  | [Artwork accepted; setup resolved; normal hooks/delivery pending](20261206-zellij-art-log.md) |
| [S01.T01](#s01-t01) |  | Phantump — standard placement and docs | Primary session, current model | Optional review offered; not requested or run | Keep implementation together; audit protocol and cursor behavior |  | [Implemented and visually accepted; README trimmed; setup resolved; normal hooks/delivery pending](20261206-zellij-art-log.md) |
