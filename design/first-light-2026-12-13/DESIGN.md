# First light · Yantrik OS

**The day is a landscape where the sunrise shows the time, work comes back as familiar objects, and holding Y lights up exactly what the resident contributed.**

## Play the scene

Open `concept.html` directly. It fits a 1280 × 800 logical surface into the viewport. Everything is local. Sunday 13 December at 08:42 is a frozen example, including the status icons. Authentication, the six sources, the local command, permission rules and receipts are fixtures in memory. Reloading resets the example.

1. **Unlock into morning.** Click or press Enter. The clock lifts, the valley opens and the line of the day draws outward from the time of return.
2. **Open the paper.** Choose Review or press R. In Notes, select **1,800 L** and compare the quote with the tank label. Use **1,200 L**. The irrigation paragraph becomes yours. The access paragraph stays gold.
3. **Ask for objects.** Press / or use the desk field. Choose the garden question. The note, picture and quote are separate destinations. Choose **Check system with Pi** for the trusted command example. P is the direct shortcut.
4. **Hold the light.** Hold the dock Y or the Y key for 250 ms, then release. Tap Y for Changes. Open the volunteer draft and take it back. The historical record stays in Changes, and the corrected note survives.
5. **Move through today's windows.** Try W or the overlapping windows icon. Tab or arrows advance, Enter commits and Escape cancels. Click a picture to go straight there. The host OS often reserves Alt+Tab, so the page also implements a latched version. The native chord commits on Alt release when the page receives those events.

D shows the desk. L locks again. The bottom-right hint opens the full guide. A title bar moves a window. Its controls minimise, resize and close. Four sample windows begin the session minimised. The first app is a focused Notes prototype. Photos, Calendar and Mail are object views for the same story. They support the actions shown, without a general editor, mail transport or account setup.

## The surface

Give the eye three distances. The farthest is Aster Valley, a layered illustration with a ringed planet, receding ridges, the observatory and reflected light. Its star field is fixed. The middle distance is one handover and the time arc. The foreground is the person's actual page or picture. Keep the foreground opaque enough to read every character over snow, the solar disc or a bright app behind it.

| Material | Recipe and use |
| --- | --- |
| Sky and water | Paint the sky, middle landscape and foreground separately. Distant ridges pick up progressively more sky colour. Water is a vertically compressed sample with broken horizontal highlights. Reflections are baked. No procedural noise runs after construction. |
| Horizon | A pale 1.3 px line with two low-opacity shoulders of 5 and 15 px. Quarter-hour ticks are 4 px and hour ticks 9 px. A filled dot with an outer ring is now. A diamond with a stem is an appointment. Offset stems vertically when labels collide. |
| Paper | Light mode uses warm stock `#fbf7e8` with dark ink `#232f2c`. Dark mode uses a dark page `#1b2230` with light ink `#f5fbff` and secondary ink `#b4c6db`. Both have 12 px corners. The prepared item's own illustration and disputed line are printed on its face. The rotated sheets sit behind the page. No decorative stack without a prepared package. |
| Glass at the edges | A 1 px rim lit from above, a dark blue base and a faint vertical colour change. The dock is 456 × 70 with 50 px targets. The Ask field is 467 × 55. The background never supplies text contrast. |
| App frame | 1000 × 595 at rest, 20 px corners, one 55 px header, 234 px navigation column and a 292 px inspector only while inspecting evidence. Use the same controls and placement in every app. No second title bar inside the app. |
| Trusted surface | Opaque `#101c2b`, 550 px wide at this size, restrained ember perimeter, shield and a plain command well. Keep the surrounding screen dim and inert. Only the shell can present a decision. The prototype cannot establish real trust inside a browser. |

Anchor the bar at y=0 with height 46. Put the greeting at (98,124), the preview at (783,105), the horizon apex at (640,526), Ask at y=611 and the dock 22 px from the bottom. Map the local civil day to x = 60 + 1160 × minute / 1440. The arc is y = 526 + 0.0002 × (x − 640)². The dawn light in the fixture is centred at x=480.5. In production pick the palette from local time, move the small time marker only on minute changes and replace the background plate only on a change of daylight band. Do not animate the sun through the sky between samples. For a repeated local hour disambiguate in the event detail.

### Colour has an owner

| Role | Ink on dark | Second cue |
| --- | --- | --- |
| Y | Gold `#ffcf79` | Forked mark, author label or 2 px contribution edge. A meeting gets this mark only for verified attribution. |
| Needs you | Ember `#ff956c` | Decision diamond, written count, disputed underline or shield. Remove on resolution. |
| System | Ice `#a5dcff` | Focus outline, handles, selection and time marker. A blue edit edge is paired with “Your correction”. |
| Reading | `#f5fbff`, secondary `#b4c6db` | Use opaque `#0c1726` behind continuous text. On pale paper use dark inks, including `#92421a` for disputed text. |

Keep scenery colours outside the semantic controls. In `crates/yantrik-design-tokens/slint/theme.slint` bind roles to semantic tokens and add high-contrast ink variants as necessary. Keep `Theme.presence` for attribution and use the decision family for requests. Do not reassign the user-selectable accent to gold or ember. Check 4.5:1 for ordinary text and 3:1 for boundaries and large text after compositing, including overrides and light mode.

### Type

The page uses system sans, Georgia for document titles, Consolas or monospace for quantities and a custom monoline SVG clock for this time. In the native kit use the bundled Barlow medium for the 53 px handover, Inter for the 19 px greeting, 17 px reading text, 15 px controls and 13 px metadata, and JetBrains Mono for times and commands. Use 11 px spaced capitals only for short section labels. Set reading lines at 1.55–1.6. Substitute Barlow semibold at 34 px for the document title if no matching serif is installed. Build the clock from tabular digits for all times. Keep its strokes at about 6% of digit height.

Use `Theme.fs-*` and `TextScale.factor` in the shell. Reflow instead of scaling down native touch targets. At 800 × 600 or 150% text scale remove the paper preview first, let the source inspector replace the note with a Back action, and scroll the trusted body independently above the reachable Decline row. Preserve the reading anchor and the original editor selection. The browser's fixed-size stage is for visual review only.

## Motion score

All durations are milliseconds. The five curves used below are explicit.

| Name | Curve |
| --- | --- |
| Arrive | cubic-bezier(0.16, 1, 0.3, 1), the kit's `Motion.arrive` |
| Travel | cubic-bezier(0.2, 0, 0, 1), the current labwc motion curve |
| Vista | cubic-bezier(0.22, 0.7, 0.13, 1) |
| Trace | cubic-bezier(0.3, 0, 0.3, 1) |
| Feedback | linear for elapsed time, CSS ease (0.25, 0.1, 0.25, 1) for short colour changes |

| Trigger | Timing and path |
| --- | --- |
| Authentication succeeds | At 0 the clock scales toward the bar over 360 Arrive, clipped by the 270 Arrive lock-face exit. The sky settles from 109.5% and near trees from 113% over 1250 Vista. One sun flare lasts 1000 Arrive, with the peak keyframe at 31%. The mountains anchor the shot. |
| Desk becomes available | The bar at +140, text at +250, Ask at +470, dock at +540 and hints at +590 each travel up 22 px over 420 Arrive. Reveal the arc both ways from now at +180 over 820 Arrive. The preview settles from 65% and 18° to 100% and 4° at +310 over 760 Arrive. Input is live throughout. |
| Point, press, open | Colour 90 Feedback. Dock lift 5 px over 160 Arrive. Paper lift 7 px over 240 Arrive. Grow the destination from its originating rectangle in 320 Travel. A visible window coming forward moves 12 px from 97% over 240 Arrive. Minimise or close into the dock in 260 Travel. Resize in 180 Arrive. |
| Evidence and ownership | Inspector enters over 420 Arrive. On successful save, a blue wash clears in 540 Arrive, leaving the edge and author label. A confirmation lasts 3200, with no looping animation. |
| Lens | From the Ask area, 64% and 185 px down to full size over 360 Arrive. Render available objects on the same update. Let each arrive over 420 Arrive with 55 between starts. Never wait for the animation to enable a result. Ordinary panels use 420 Arrive. |
| Trusted request | Panel settles over 420 Arrive. Block grants for the first 700. Once armed by a valid press, the session edge fills over 450 linear. Require release inside. Update expiry only when the displayed second changes. |
| Hold Y | At press the tile depresses. At 250 switch ownership edges on in place. A single gold stroke travels from Y to each visible contribution over 560 Trace, cut at 545 as it leaves. A 240 Arrive highlight settles to solid ink. On release remove all marks immediately. |
| Switch | One stack opens in 340 Arrive. Step the whole stack together over 300 Travel with 240 ease brightness change. The time marker glides in 180 Travel. Commit directly from the selected picture. Cancel restores the prior order and focus. |

Add named long-duration tokens alongside `Motion.press/pop/settle/leave`. Gate all travel on `Motion.large`. For reduced motion, apply final geometry in one transaction, use a cut for the lock, and keep only static focus and armed states. The concept honours `prefers-reduced-motion`. Hold recognition and the permission guard retain their full durations. No sound, perpetual pulse, video wallpaper, idle animation loop or polling for an invented work state.


## Porting map

Paths below are relative to the read-only checkout. **UI** means `crates/yantrik-ui-slint/ui`, **Kit** means `crates/yantrik-ui-kit/slint`, **Rust** means `crates/yantrik-ui/src`, and **Switch** means `crates/yantrik-switcher`. The following is a proposal against the checked-in code. The HTML uses DOM surfaces and one-shot canvas painting. It does not ship a renderer or change any Wayland protocol.

The software budget is about **96 ms for a full-screen Slint repaint**. Even dropping to 10 frames per second would consume almost the entire budget. Aim for one final large paint per state change, plus bounded local feedback. Every effect must communicate its final meaning when animation is disabled.

| Effect and owner | GPU tier | Slint software / VM tier |
| --- | --- | --- |
| Lock and valley · Kit `lock_view.slint`, UI `lock.slint`, `desktop.slint` | Share a public scene key between `YLockView`, the session locker and the desk. Keep three textures. Transform those textures and one small additive sun sprite after authentication. Use a clean, public clock glyph for the departure. | Precompose the valley at output scale when selected, following the existing lock wallpaper cache pattern. Reuse the same horizon registration on both sides. Replace the lock with the ready desk in one paint. Skip flare, zoom and animated digits. Damage only clock bounds on minute change. |
| Day arc · UI `components/desk_bridge.slint` | Feed `BridgeState` and `BridgeEvent.minute` into a cached Slint Path or texture. Use two rectangular clips for the time-origin reveal and a small image for the marker halo. | Bake ticks and shoulders into a transparent strip. Blit once. Move one dot, ring and time label only when their value changes. Invalidate the union of old and new bounds. Repaint event labels only on schedule change. |
| Return and paper · UI `desktop.slint`, `components/one_true_line.slint`, Rust `wire/bridge.rs` | Add a prepared-object model keyed by stable ID and revision. One precomposed tilted preview texture can translate, scale and settle. Supply its final rectangle as the open origin. | Rasterise the tilted stock, lip and thumbnail once on the worker. Place one image with crisp live title and action alongside. Swap the handover atomically. No runtime rotation, opacity tree or shadow. |
| Glass, light, hover and elevation · Kit `y_shadow.slint`, `app_header.slint`, UI `components/grounded_dock.slint` | Use gradients, premultiplied edge textures and a cached nine-slice shadow. Move only the targeted dock tile. Backdrop sampling is unnecessary. | Use flat opaque bases, baked gradient rims, separators and a 1 px selection keyline. Remove shadows. Answer press with local fill or edge changes. Keep dock hit rectangles fixed. |
| Opening, minimising, restoring, changing boxes and focus · Kit `app_window.slint`, `window_chrome.slint`, UI `app.slint` | Use a single compositor-owned window picture. Retarget from the current in-flight box when interrupted. Start at the object when known, otherwise at the dock. Raise an existing window with a short settle only if the view really changes. | Make map, focus and box changes cuts. A selected dock underline hands off to the app header edge in the final frame. Request labwc `off` for the slowest VM. Its automatic pixman choice is currently `plain`, which can still move a picture. |
| Notes, evidence and correction · Kit `AppWindow`, `AppHeader`, `y_pane_divider.slint`, `apps/notes/ui/app.slint` | Give the frame one title, header actions and a stable reading anchor. Animate the inspector clip over its final layout. On a successful revision write highlight only the revised range. | Compute one final layout including the optional source column. Restore the stable block and pixel offset. Replace the contribution edge and author line in place on save. No animated reflow or wash. |
| Lens and objects · UI `components/intent_lens.slint`, Rust `wire/lens_deeds.rs` | Extend the deed model with actual destination ID, thumbnail, accessible title, status and revision. Composite one Lens texture from Ask. Reveal the returned tiles in the same order as their focus order. | Place an opaque panel once. Batch the initial model, reserve fixed thumbnail bounds and update only ready images by ID. Show the document's type and title if preview generation fails. No artificial stagger or loading interval. |
| Permission · UI `app.slint`, `components/intent_lens.slint`, `command_box.slint`, `session_allow_row.slint` | Place a shell-owned `ApprovalCard` over a blocking scrim. Mask a 2 px elapsed edge. Keep the exact command fixed throughout a press. | One opaque placement, a static shield and at most four damage updates to the edge during a hold. Change the armed label once. Keep the countdown in a fixed-width small rectangle. No full-screen dim animation. |
| Hold Y · Kit `y_hold.slint`, `reveal.slint`, `y_ink.slint`, Rust `reveal.rs` | Use app-local ownership masks and a one-shot clipped stroke to visible verified ranges. A temporary compositor layer can join dock and window only if visibility and geometry are known. No screenshots on press. | Prepare ID sets in the 250 ms recognition interval. One local tile response. Apply final 2 px gold edges, dim only unmatched content once and show the compact list of contributions. One restore per changed surface. No stroke, opacity ramp, blur or desktop overlay. |
| Changes and Take back · Kit `y_receipt_row.slint`, Rust `receipts.rs` | Resolve each receipt to the exact app object. Refresh the affected record, app and desk together on a committed reversal. Present a short local confirmation. | Same data transaction. Update the row in place to a historical entry and invalidate only affected rows, count and event post. The edited note never flickers or reloads. |
| Window stack and time · Switch `src/model.rs`, `src/main.rs`, `ui/switcher.slint` | Preserve the real window aspect with `fit`. Move one continuous depth parameter, dim with navy, align the selected picture's bottom left to its caption. Map focus times to a shallower version of the desk curve. | Use cached scaled thumbnails and the existing uncovered-pane calculation. Snap the stack once per coalesced selection, with a solid veil on deeper panes. Update the caption and time marker together. No translucent full-card layers or resampling between positions. |

## State that earns the effects

**Return.** Publish one generation to the status bar, primary line, Changes and Lens. Resolve trusted requests before linked questions, prepared packages and resume destinations. A question tied to a particular package counts once. Later leaves that decision reachable. Do not show a reassuring empty state for a stale feed, a missing calendar or an unavailable ledger. A failed preparation cannot advertise a ready note. Suppress a missing preview and omit unavailable event markers. Keep private or locked content out of every preview cache. Replace ordinary overlays through one coordinator and restore the opener's focus. The prototype displays known sample state.

**Attribution.** Extend the object contract with actor identity, stable object and block IDs, revision at write, current revision and reversal capability. Check these at paint, open and reversal. A human edit removes the affected span from Y's set. Label the history even when reversal is no longer safe. If a revision differs, disable Take back and offer the diff. A successful draft removal is distinct from recalling a delivered message. Do not apply gold by inferring an author from text, colour, the title or the mere presence of a receipt.

The dock already uses `YHold.take-click()`. Preserve capture cancellation and suppression of the trailing click. Keep the Rust worker's 200 ms per-app limit, 1 s renewal, 3 s lease, 30 s upper bound, sequence checks and best-effort off. Keep `app.reveal` restricted to the shell. Prewarm a generation-indexed set and dispatch in parallel. In `frameworks/yantrik-app/src/window.rs` compare semantic ID sets before rebuilding the model. In Kit `app_window.slint` reserve the action and search geometry while the reveal status is visible. Today the bindings can empty those controls. Apps without granular ownership can use `Reveal.rest` once. Never dim lock, credentials or decisions. If software opacity still rebuilds the tree, add a retained normal and dimmed buffer path with verified rectangles restored from normal pixels. That caching path requires renderer work.

**Trust.** Keep `ApprovalCard.allow-ready`, independent `CommandBox` visibility, `card_watch::PRESS_GUARD` and the Rust `can_session` decision. For eligible commands put session first, then Decline and Allow once. A press that begins during the guard cannot mature. Bind pointer-down to the request, verified actor, action, scope and eligibility. Revalidate on release. Cancel on leaving, capture loss, scope or queue change, lock, expiry and blur. Release early does nothing. No automatic downgrade to a once grant. A failed session installation after a successful single grant must say so. Omit the broad control for ineligible actions, including mail sends. Escape, outside clicks, synthetic activation, Enter and Space never grant permission. Escape also leaves the request in place. Decline and evidence remain keyboard accessible. The pointer-only grant rule follows round two. Accessible affirmative input needs a separately reviewed trusted gesture in the real shell.

## What labwc already does and what must change

The source of truth here is `packaging/labwc/README.md`, the patch series in `debian-patches/` and `labwc-window-switcher-renderer-unstable-v1.xml`.

1. **Reuse the motion patch.** `yantrik-motion.patch` already owns a snapshot including decorations, a non-interactive `wlr_scene_buffer`, final real view geometry, frame scheduling, interruption and cut paths. It stores `zwlr_foreign_toplevel_handle_v1.set_rectangle` per view and in a 64-app ring. Current open/close is 200 ms, minimise/restore 260 and box changes 180. Add separate open, close and focus timings for this score. Update the shared curve table and tests in the patched motion core. Keep drag-resize direct. Clear every picture and restore real opacity on unmap, inactive session, failed capture, output loss, lock and reconfiguration.
2. **Give objects a one-use origin.** The persistent icon rectangle cannot also describe a particular preview. Add a trusted launch token with output-local source bounds, scale, target app and short expiry. Consume it on matching map or focus, then discard it. Never replace the minimise target with a document rectangle. Capture at physical output scale with correct crop and premultiplied alpha. Disable transitional input to obscured controls or cut on first interaction before delivering it. Never route a click through a travelling snapshot to an unrelated view.
3. **Join lock and desk safely.** Keep all secrets in the real locker. Share only the prepared public background key, registration and output scale. Begin the optional texture sequence on the first authorised desktop frame. No loan of a lock buffer, captured password field or private desktop preview across the boundary. The GPU shell needs textured transforms for the panorama and paper because the current Slint motion vocabulary has no general scale transform. Implement them in a renderer node or a trusted, output-local compositor scene. The static plate path works without this extension.
4. **Constrain cross-window light.** App-local ink needs no compositor change. For strokes spanning surfaces add a short-lived, input-transparent trusted scene node, clipped against occlusion, output and protected surfaces. Accept validated visible rectangles for the active reveal generation only. Drop stale endpoints, obstructed paths and unknown ownership. Do not extend the separate window locator into general screen capture. If geometry is unavailable, omit the connecting stroke.
5. **Keep selection in labwc.** The current launched renderer receives session windows, `idle_ms`, selection and key events. It can ack, select and request v2 captures. It cannot raise a window or take input. Preserve the 100 ms quick-switch bypass and 300 ms fallback contract in `src/handover.rs`. Add an explicit acceptance/fallback reply to settle the late-ack race. For mouse support let labwc hit-test renderer-supplied rectangles against the current session and route selection and commit itself. Cancel invalid IDs. Keep the renderer's existing keyboard benefits and compositor-owned Alt release.
6. **Keep pictures cheap.** Switch currently uses a Slint software renderer and sealed-memory thumbnails. Its 500 ms front-card refresh and critically damped spring with stiffness 15 are existing behaviour. Use a GPU-capable adapter or compositor-side textured stack for the full tier. Extend capture with damage generations, optional renderer-compatible buffer handles and explicit lifetime fences. Request an update only on changed content while visible. Discard pictures on lock, private transition, end or view destruction. Keep software capture and icon/title fallback. Treat all titles as untrusted text. Derive local times from the session sample and idle durations. Unknown time gets no invented point. Use the true day boundary for older windows.

The existing labwc governor measures extra frame cost against 8 ms GPU and 16 ms pixman, stepping down after three over-budget completed transitions outside its startup exclusion. Keep that governor and the full → plain → fade → off ladder. The 96 ms figure is a separate client repaint cost. Honor both. Wire the user's reduced-motion choice to `MotionPrefs.reduced` and labwc's reduced setting. A client must not start large transitions because the compositor happens to have a GPU.

## Acceptance before shipping

- Leave each of lock, desk, Notes and a held reveal still for 60 seconds. Inspect client damage and compositor frame counters. Expect zero animation frames after settling. Permit real clock changes, actual incoming data and an active expiry. Unchanged lease renewals must not replace a model.
- Record first usable frame, largest damage rectangle, capture latency and extra compositor cost at 1280 × 800 on GPU and software. Verify no second full paint for decoration. Repeat with missing thumbnails, interrupted opens, a moved window, output unplug and reduced motion.
- Run the garden sequence in both directions. Verify 1,200 L everywhere after save, the access block alone remains Y's inside the document, the removed draft disappears from Mail and its receipt remains. Change a revision between inspection and reversal and require a conflict.
- Test a 699 ms press start, 449 ms session release, exit and re-entry, expired request, keyboard activation, missing verified identity and a changed queue head. None may confer a permission. Test a legitimate once and session grant separately. Confirm the next request resets visibility and focus.
- Exercise switcher quick release, long hold, rapid reversal, stale capture, renderer death and an empty list. Only one switcher may appear. On every exit verify focus, pointer target, window opacity and stacking.
- Test at 800 × 600, large text, high contrast and reduced motion. Verify the decision, source figure, focus ring and decline action stay visible and that hover never carries essential information.

These are port acceptance checks. No native build, GPU measurements or VM performance claims are implied by this concept.

