# Zellij artwork design decisions

Date: 2026-12-06. Status: implemented; automated and user visual acceptance complete. Delivery commit approved.

## Outcome and current contract

Restore native artwork inside Zellij 0.46.0 and document the compatibility behavior. Preserve automatic text fallback, explicit protocol selection, terminal stream checks, image sizing, transparency, inline output and terminal restoration.

Current detection and rendering are in [inline_image.rs](../src/inline_image.rs), with mode selection in [command.rs](../src/command.rs). The [brief](brief.md#art) and [protocol design](20261119-art-protocol-design.md) describe the shipped ratatui-image behavior. User instructions and accepted decisions below govern this scoped change; historical implementation permissions do not apply.

## Evidence checked on 2026-12-06

- The user reports Zellij 0.46.0; forcing Sixel did not display an image. The host terminal and automatic output's exact appearance have not been established.
- [Zellij 0.46.0's parser](https://github.com/zellij-org/zellij/blob/v0.46.0/zellij-server/src/panes/kitty_graphics/parser.rs#L478-L488) rejects `U=1` with `ENOTSUPPORTED`. Standard Kitty placements are supported. The pinned ratatui-image encoder always uses Unicode placements for Kitty, so a successful basic graphics probe does not establish placement compatibility.
- [Zellij integration](https://zellij.dev/documentation/integration.html) specifies `ZELLIJ=0` inside sessions. Test presence rather than interpreting its value as a boolean. This identifies the environment; it does not prove image support.
- [Kitty feature queries](https://sw.kovidgoyal.net/kitty/graphics-protocol/#querying-support-for-protocol-features) can report Unicode placement support. Older implementations may ignore the query; silence is inconclusive. A new feature-query implementation is outside this scoped workaround.
- [Zellij PR #5878](https://github.com/zellij-org/zellij/pull/5878), superseding [#5531](https://github.com/zellij-org/zellij/pull/5531), remains open. Current upstream parser source still rejects `U=1`. [ratatui-image issue #207](https://github.com/ratatui/ratatui-image/issues/207) also remains open. Recheck these sources before removing the workaround; no release with the fix is claimed.

## D01 — Native placement in Zellij

- Options: A adds standard Kitty placement for Zellij and retains native quality; B forces text blocks and is smaller but loses native quality.
- Recommendation: A, because it restores native artwork.
- User response: “A. make sure the workaround is documented. Is this detectable? Is it fixed upstream”
- Accepted: use standard placement for Kitty output in Zellij. Document the cause, automatic selection, host capability requirement, upstream links and removal conditions. Text-only fallback as the solution is rejected.
- Implementation proposal: retain Picker acquisition and existing capability/cell-size detection. Select standard placement when `ZELLIJ` is present and the selected protocol is Kitty, including explicit `--protocol kitty`. Keep the existing encoders elsewhere. Do not infer support solely from environment variables or run a Zellij version subprocess.
- Standard placement remains valid after future Unicode support is added, so no version cutoff is required. `ZELLIJ` can be missing or stale, especially across SSH; document that limitation. Do not promise that forced protocols work on unsupported hosts.
- Reuse crop/resize/padding and frame output/cleanup. Add a bounded standard-placement encoder, using quiet direct image transmission with chunks and explicit cursor handling. Retain images in scrollback after command exit, avoid identifier collisions across invocations, and preserve original pixel dimensions. Do not rewrite ratatui-image's encoded strings.
- Ben's real-pane visual check is required after local automated checks. The earlier proposal disclosed this dependency; selection of A accepted that involvement. Local tests establish emitted bytes and simulated terminal behavior, not actual visual success.

## Proposed implementation stage

One stage implements selection, standard Kitty encoding, regression tests and user documentation. See the [implementation plan](20261206-zellij-art-plan.md).

## Approval update — 2026-12-06

The user approved implementation on a new branch: “ok good. branch off and work on it”. The user then approved branch push and PR creation: “push branch and PR when done”. A concrete commit proposal and real-pane visual acceptance remain pending; no review agent is approved. The [implementation log](20261206-zellij-art-log.md) records actual work and scoped permissions.

## Detection clarification — 2026-12-06

The user asked whether Zellij detection must be combined with feature detection. Confirmed: automatic native Kitty output requires matching terminal streams, Picker-detected Kitty support and presence of `ZELLIJ`. The environment variable chooses placement compatibility; it never establishes graphics support. No detected image protocol retains blocks/ASCII fallback. An explicit Kitty override retains the caller's existing assertion of support. User response: “ok good. branch off and work on it”.

## Acceptance update — 2026-12-06

After receiving the fitted, numeric-width and original-image test commands, file summary and exact commit proposal, the user answered “y” to the conditional request confirming visual checks and approving `art: S01.T01 support Kitty images in Zellij`. Automated acceptance is recorded in the [run log](20261206-zellij-art-log.md). An independent review was offered but not requested or run. The approved branch push and PR follow the delivery commit; no merge is authorized.
