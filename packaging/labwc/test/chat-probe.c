// Headless labwc startup client for #2059. Use separate connections for the two apps.
#define _GNU_SOURCE
#include <assert.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <unistd.h>
#include <wayland-client.h>
#include "xdg-shell.h"
#include "launch-origin.h"
#include "pointer.h"
#include <linux/input-event-codes.h>

struct window {
	struct wl_display *display;
	struct wl_compositor *compositor;
	struct wl_shm *shm;
	struct wl_surface *surface;
	struct xdg_wm_base *wm;
	struct zyantrik_launch_origin_v1 *origin;
	struct zwlr_virtual_pointer_manager_v1 *pointer;
	int width, height, color;
	bool active, maximized, fullscreen, terminal, saw_narrow;
	bool defer_inactive;
	uint32_t deferred;
	struct xdg_toplevel *top, *parent;
};

static void
global(void *data, struct wl_registry *registry, uint32_t id, const char *type, uint32_t version)
{
	struct window *w = data;
	if (!strcmp(type, "wl_compositor")) {
		w->compositor = wl_registry_bind(registry, id, &wl_compositor_interface, 1);
	} else if (!strcmp(type, "wl_shm")) {
		w->shm = wl_registry_bind(registry, id, &wl_shm_interface, 1);
	} else if (!strcmp(type, "xdg_wm_base")) {
		w->wm = wl_registry_bind(registry, id, &xdg_wm_base_interface, 1);
	} else if (!strcmp(type, "zwlr_virtual_pointer_manager_v1")) {
		w->pointer = wl_registry_bind(registry, id, &zwlr_virtual_pointer_manager_v1_interface, 1);
	} else if (!strcmp(type, "zyantrik_launch_origin_v1") && version >= 7) {
		w->origin = wl_registry_bind(registry, id, &zyantrik_launch_origin_v1_interface, 7);
	}
}

static void removed(void *d, struct wl_registry *r, uint32_t id) {}
static void ping(void *d, struct xdg_wm_base *wm, uint32_t serial) { xdg_wm_base_pong(wm, serial); }
static void closed(void *d, struct xdg_toplevel *top) { exit(1); }

static void
configure(void *data, struct xdg_toplevel *top, int width, int height, struct wl_array *states)
{
	struct window *w = data;
	w->active = false;
	w->maximized = false;
	w->fullscreen = false;
	uint32_t *state;
	wl_array_for_each(state, states) {
		w->active |= *state == XDG_TOPLEVEL_STATE_ACTIVATED;
		w->fullscreen |= *state == XDG_TOPLEVEL_STATE_FULLSCREEN;
		w->maximized |= *state == XDG_TOPLEVEL_STATE_MAXIMIZED;
	}
	if (width > 0 && height > 0) {
		w->saw_narrow |= width == 816;
		w->width = width;
		w->height = height;
		if (w->terminal && !w->maximized) {
			w->width -= w->width % 13;
			w->height -= w->height % 21;
		}
	}
}

static void
draw(void *data, struct xdg_surface *surface, uint32_t serial)
{
	struct window *w = data;
	/* A busy app can skip an intermediate configure and commit only
	 * the latest one once the user clicks back into it. */
	if (w->defer_inactive && !w->active) {
		w->deferred = serial;
		return;
	}
	xdg_surface_ack_configure(surface, serial);
	int fd = memfd_create("chat-probe", MFD_CLOEXEC);
	int bytes = w->width * w->height * 4;
	assert(fd >= 0 && !ftruncate(fd, bytes));
	uint32_t *pixels = mmap(NULL, bytes, PROT_WRITE, MAP_SHARED, fd, 0);
	assert(pixels != MAP_FAILED);
	for (int i = 0; i < bytes / 4; ++i) {
		pixels[i] = w->color;
	}
	munmap(pixels, bytes);
	struct wl_shm_pool *pool = wl_shm_create_pool(w->shm, fd, bytes);
	struct wl_buffer *buffer = wl_shm_pool_create_buffer(pool, 0, w->width, w->height,
		w->width * 4, WL_SHM_FORMAT_XRGB8888);
	wl_shm_pool_destroy(pool);
	close(fd);
	wl_surface_attach(w->surface, buffer, 0, 0);
	wl_surface_damage(w->surface, 0, 0, w->width, w->height);
	wl_surface_commit(w->surface);
	wl_buffer_destroy(buffer);
}

static void
open_window(struct window *w, const char *name)
{
	static const struct wl_registry_listener registry_listener = {global, removed};
	static const struct xdg_wm_base_listener wm_listener = {ping};
	static const struct xdg_surface_listener surface_listener = {draw};
	static const struct xdg_toplevel_listener top_listener = {.configure = configure, .close = closed};
	if (!w->display) {
		w->display = wl_display_connect(NULL);
		assert(w->display);
		struct wl_registry *registry = wl_display_get_registry(w->display);
		wl_registry_add_listener(registry, &registry_listener, w);
		assert(wl_display_roundtrip(w->display) >= 0);
		assert(w->wm && w->compositor && w->shm);
		xdg_wm_base_add_listener(w->wm, &wm_listener, w);
	}
	w->surface = wl_compositor_create_surface(w->compositor);
	struct xdg_surface *surface = xdg_wm_base_get_xdg_surface(w->wm, w->surface);
	xdg_surface_add_listener(surface, &surface_listener, w);
	struct xdg_toplevel *top = xdg_surface_get_toplevel(surface);
	w->top = top;
	if (w->parent) {
		xdg_toplevel_set_parent(top, w->parent);
	}
	xdg_toplevel_add_listener(top, &top_listener, w);
	xdg_toplevel_set_app_id(top, name);
	xdg_toplevel_set_title(top, name);
	if (w->fullscreen) {
		xdg_toplevel_set_fullscreen(top, NULL);
	} else if (w->maximized) {
		xdg_toplevel_set_maximized(top);
	}
	wl_surface_commit(w->surface);
}

static void
settle(struct window *a, struct window *b)
{
	for (int i = 0; i < 20; ++i) {
		assert(wl_display_roundtrip(a->display) >= 0);
		if (b) {
			assert(wl_display_roundtrip(b->display) >= 0);
		}
		usleep(10000);
	}
}

static void
press(struct zwlr_virtual_pointer_v1 *pointer, struct window *shell, struct window *app, int x, uint32_t button)
{
	static uint32_t now = 500;
	now += 500;
	zwlr_virtual_pointer_v1_motion_absolute(pointer, now, x, 320, 1280, 720);
	zwlr_virtual_pointer_v1_frame(pointer);
	zwlr_virtual_pointer_v1_button(pointer, now + 10, button, WL_POINTER_BUTTON_STATE_PRESSED);
	zwlr_virtual_pointer_v1_button(pointer, now + 20, button, WL_POINTER_BUTTON_STATE_RELEASED);
	zwlr_virtual_pointer_v1_frame(pointer);
	settle(shell, app);
	printf("click at %d: shell active %d, app active %d\n", x, shell->active, app->active);
}

static void
click(struct zwlr_virtual_pointer_v1 *pointer, struct window *shell, struct window *app, int x)
{
	press(pointer, shell, app, x, BTN_LEFT);
}

static void
shortcut(struct window *shell, struct window *app, bool open)
{
	if (open) {
		zyantrik_launch_origin_v1_open_chat(shell->origin, 464);
	} else {
		zyantrik_launch_origin_v1_beside_chat(shell->origin, "", 0);
	}
	settle(shell, app);
}

int main(void)
{
	struct window shell = {.width = 1280, .height = 720, .color = 0x123456, .maximized = true};
	struct window note = {.width = 1100, .height = 640, .color = 0x654321};
	struct window calc = {.width = 950, .height = 650, .color = 0x313131, .maximized = true};
	struct window video = {.width = 1000, .height = 630, .color = 0x808080, .fullscreen = true};
	struct window term = {.width = 990, .height = 630, .color = 0x212121, .terminal = true, .maximized = true};
	struct window browser = {.width = 960, .height = 600, .color = 0x536154, .maximized = true};
	struct window half = {.width = 830, .height = 500, .color = 0x466135};
	struct window dock = {.width = 900, .height = 640, .color = 0x87abcd};
	setbuf(stdout, NULL);
	open_window(&shell, "yantrik-ui");
	settle(&shell, NULL);
	printf("shell active %d, trusted %d\n", shell.active, !!shell.origin);
	assert(shell.active && shell.origin);
	zyantrik_launch_origin_v1_beside_chat(shell.origin, "yantrik-notes", 464);
	settle(&shell, NULL);
	open_window(&note, "yantrik-notes");
	settle(&shell, &note);
	printf("chat active %d, note active %d, width %d\n", shell.active, note.active, note.width);
	assert(!note.origin && !note.active && shell.active && note.width == 1280 - 464);
	assert(shell.pointer);
	struct zwlr_virtual_pointer_v1 *pointer =
		zwlr_virtual_pointer_manager_v1_create_virtual_pointer(shell.pointer, NULL);
	click(pointer, &shell, &note, 300);
	assert(note.active && !shell.active);
	/* The volume indicator has the same authenticated connection as the shell. */
	struct window pill = {.display = shell.display, .wm = shell.wm, .compositor = shell.compositor,
		.shm = shell.shm, .width = 130, .height = 40, .color = 0xaaaaaa};
	open_window(&pill, "Yantrik OSD");
	settle(&shell, &note);
	zyantrik_launch_origin_v1_focus_chat(shell.origin);
	settle(&shell, &note);
	assert(!note.active && shell.active);
	assert(!pill.active);
	/* Reaching it a second time proves the shell did not cover the app. */
	click(pointer, &shell, &note, 300);
	assert(note.active && !shell.active);
	click(pointer, &shell, &note, 1100);
	assert(!note.active && shell.active);
	/* Move Notes 100 px left. The point at 780 is now over the shell.
	 * Clicking there must still leave Notes reachable. */
	press(pointer, &shell, &note, 300, BTN_MIDDLE);
	click(pointer, &shell, &note, 780);
	assert(shell.active && !note.active);
	click(pointer, &shell, &note, 1100);
	click(pointer, &shell, &note, 300);
	assert(note.active && !shell.active);
	struct window dialog = {.display = note.display, .wm = note.wm, .compositor = note.compositor,
		.shm = note.shm, .width = 290, .height = 170, .color = 0x664433, .parent = note.top};
	open_window(&dialog, "note-dialog");
	settle(&shell, &note);
	assert(dialog.active);
	click(pointer, &shell, &note, 1100);
	assert(shell.active && !dialog.active);
	click(pointer, &shell, &note, 300);
	assert(dialog.active && !shell.active);
	click(pointer, &shell, &note, 1100);
	assert(shell.active);
	zyantrik_launch_origin_v1_beside_chat(shell.origin, "terminal", 420);
	settle(&shell, NULL);
	open_window(&term, "terminal");
	settle(&shell, &term);
	assert(shell.active && !term.maximized && term.width == 858);
	click(pointer, &shell, &term, 1100);
	click(pointer, &shell, &term, 300);
	assert(term.active);
	click(pointer, &shell, &term, 1100);
	assert(shell.active);
	/* An unrelated window over the chat must not receive the next click
	 * after the voice key or a click on the exposed part of the shell. */
	open_window(&browser, "browser");
	settle(&shell, &browser);
	assert(browser.active && browser.maximized);
	zyantrik_launch_origin_v1_focus_chat(shell.origin);
	settle(&shell, &browser);
	assert(shell.active && !pill.active && !browser.active);
	click(pointer, &shell, &browser, 300);
	assert(shell.active && !browser.active);
	open_window(&half, "partial");
	settle(&shell, &half);
	assert(half.active);
	click(pointer, &shell, &half, 1230);
	assert(shell.active && !half.active);
	click(pointer, &shell, &half, 300);
	assert(shell.active && !half.active);
	zyantrik_launch_origin_v1_beside_chat(shell.origin, "yantrik-calculator", 404);
	settle(&shell, NULL);
	open_window(&calc, "yantrik-calculator");
	settle(&shell, &calc);
	printf("second launch active %d, maximized %d width %d\n", calc.active, calc.maximized, calc.width);
	assert(shell.active && !calc.active && !calc.maximized && calc.width <= 1280 - 420);
	/* Narrowing again must leave the calculator reachable. Widening from
	 * 380 to 560 plus margins covers its edge, so a click raises chat. */
	zyantrik_launch_origin_v1_chat_inset(shell.origin, 584);
	zyantrik_launch_origin_v1_chat_inset(shell.origin, 404);
	click(pointer, &shell, &calc, 1100);
	click(pointer, &shell, &calc, 300);
	assert(calc.active && !shell.active);
	zyantrik_launch_origin_v1_chat_inset(shell.origin, 584);
	click(pointer, &shell, &calc, 1100);
	click(pointer, &shell, &calc, 300);
	assert(shell.active && !calc.active && calc.width == 860);
	zyantrik_launch_origin_v1_beside_chat(shell.origin, "", 0);
	settle(&shell, &calc);
	printf("restored active %d, maximized %d width %d\n", calc.active, calc.maximized, calc.width);
	assert(calc.maximized && calc.width == 1280);
	settle(&shell, &term);
	printf("restored terminal active %d, maximized %d width %d\n", term.active, term.maximized, term.width);
	assert(term.maximized && term.width == 1280);
	settle(&shell, &note);
	assert(note.width == 816); /* Launched beside chat. No previous box. */
	zyantrik_launch_origin_v1_focus_chat(shell.origin);
	settle(&shell, &calc);
	assert(shell.active);
	/* A drag while the app is starting also updates its pending offer. */
	zyantrik_launch_origin_v1_beside_chat(shell.origin, "yantrik-video", 420);
	zyantrik_launch_origin_v1_chat_inset(shell.origin, 584);
	settle(&shell, NULL);
	open_window(&video, "yantrik-video");
	settle(&shell, &video);
	printf("video active %d, fullscreen %d width %d\n", video.active, video.fullscreen, video.width);
	assert(shell.active && !video.active && !video.fullscreen && video.width == 1280 - 584);
	zyantrik_launch_origin_v1_beside_chat(shell.origin, "", 0);
	settle(&shell, &video);
	printf("restored video active %d, fullscreen %d width %d\n", video.active, video.fullscreen, video.width);
	assert(video.fullscreen && video.width == 1280);
	open_window(&dock, "yantrik-notes");
	settle(&shell, &dock);
	printf("dock launch active %d, width %d\n", dock.active, dock.width);
	assert(!dock.origin && !shell.active && dock.active && dock.width > note.width);
	/* Leave a known left edge. Repeated calls must not save the narrow box. */
	int original_height = dock.height;
	press(pointer, &shell, &dock, 300, BTN_FORWARD);
	for (int n = 0; n < 2; ++n) {
		shortcut(&shell, &dock, true);
		assert(dock.width == 816 && shell.active);
		shortcut(&shell, &dock, false);
		printf("ordinary restore %d: %d x %d\n", n, dock.width, dock.height);
		assert(dock.width == 900 && dock.height == original_height);
		click(pointer, &shell, &dock, 70);
		assert(dock.active);
	}
	/* Super+K gives the chat the keyboard, but the app that was in
	 * front stays reachable in the space beside it. */
	zyantrik_launch_origin_v1_open_chat(shell.origin, 464);
	settle(&shell, &dock);
	printf("shortcut active %d, app active %d, width %d\n", shell.active, dock.active, dock.width);
	assert(shell.active && !dock.active && dock.width == 816);
	click(pointer, &shell, &dock, 300);
	assert(dock.active && !shell.active);
	/* The next open sees a clear strip. Leave a manually moved window
	 * exactly where it is, with its right edge now left of x=780. */
	press(pointer, &shell, &dock, 300, BTN_MIDDLE);
	zyantrik_launch_origin_v1_open_chat(shell.origin, 464);
	settle(&shell, &dock);
	assert(shell.active && !dock.active);
	click(pointer, &shell, &dock, 780);
	assert(shell.active && !dock.active);
	click(pointer, &shell, &dock, 300);
	assert(dock.active && !shell.active);
	zyantrik_launch_origin_v1_beside_chat(shell.origin, "", 0);
	settle(&shell, &dock);
	assert(dock.width == 816);
	click(pointer, &shell, &dock, 780);
	assert(shell.active && !dock.active);

	struct window cells = {.width = 988, .height = 546, .terminal = true};
	open_window(&cells, "ordinary-terminal");
	settle(&shell, &cells);
	shortcut(&shell, &cells, true);
	assert(cells.width == 806);
	shortcut(&shell, &cells, false);
	assert(cells.width == 988 && cells.height == 546);

	struct window resize = {.width = 980, .height = 560};
	open_window(&resize, "resize");
	settle(&shell, &resize);
	shortcut(&shell, &resize, true);
	press(pointer, &shell, &resize, 300, BTN_SIDE);
	assert(resize.width == 712);
	shortcut(&shell, &resize, false);
	assert(resize.width == 712);

	struct window snap = {.width = 980, .height = 560};
	open_window(&snap, "snap");
	settle(&shell, &snap);
	shortcut(&shell, &snap, true);
	press(pointer, &shell, &snap, 300, BTN_EXTRA);
	assert(snap.width > 0 && snap.width <= 640);
	int snapped = snap.width;
	shortcut(&shell, &snap, false);
	assert(snap.width == snapped);
	/* A small app that only moved also gets its position back. */
	struct window small = {.width = 620, .height = 540};
	open_window(&small, "small");
	settle(&shell, &small);
	press(pointer, &shell, &small, 600, BTN_BACK);
	shortcut(&shell, &small, true);
	assert(small.width == 620 && shell.active);
	shortcut(&shell, &small, false);
	click(pointer, &shell, &small, 900);
	assert(small.active);
	click(pointer, &shell, &small, 390);
	assert(shell.active && !small.active);

	struct window minimized = {.width = 960, .height = 560};
	open_window(&minimized, "minimized");
	settle(&shell, &minimized);
	shortcut(&shell, &minimized, true);
	xdg_toplevel_set_minimized(minimized.top);
	settle(&shell, &minimized);
	shortcut(&shell, &minimized, false);
	assert(minimized.width == 816 && !minimized.active);
	/* Leave the app's connection unread past the configure timeout. Close
	 * chat before it has a chance to answer even the first resize. */
	struct window slow = {.width = 950, .height = 540};
	open_window(&slow, "slow");
	settle(&shell, &slow);
	shortcut(&shell, NULL, true);
	assert(shell.active && !slow.saw_narrow);
	shortcut(&shell, &slow, false);
	assert(slow.saw_narrow && slow.width == 950 && slow.height == 540);

	/* A terminal can also answer late but before close. */
	struct window late = {.width = 988, .height = 546, .terminal = true};
	open_window(&late, "late");
	settle(&shell, &late);
	shortcut(&shell, NULL, true);
	settle(&shell, &late);
	assert(late.width == 806);
	shortcut(&shell, &late, false);
	assert(late.width == 988 && late.height == 546);

	/* Toggling the same snap again must recover the natural geometry.
	 * Checking just the visible box would miss a lost tile. */
	for (int i = 0; i < 2; ++i) {
		uint32_t button = i ? BTN_TASK : BTN_RIGHT;
		struct window tiled = {.width = 930, .height = 540};
		open_window(&tiled, i ? "region" : "edge");
		settle(&shell, &tiled);
		press(pointer, &shell, &tiled, 600, button);
		int width = tiled.width;
		assert(width == (i ? 960 : 640));
		shortcut(&shell, &tiled, true);
		assert(shell.active && tiled.width <= 816);
		click(pointer, &shell, &tiled, 320);
		assert(tiled.active);
		shortcut(&shell, &tiled, false);
		assert(tiled.width == width);
		click(pointer, &shell, &tiled, 1100);
		assert(tiled.active);
		press(pointer, &shell, &tiled, 1100, button);
		assert(tiled.width == 930 && tiled.height == 540);
	}

	/* Move into the strip while chat is up. The next shortcut borrows
	 * that position, not the original one or the temporary one. */
	struct window again = {.width = 940, .height = 540};
	open_window(&again, "again");
	settle(&shell, &again);
	shortcut(&shell, &again, true);
	click(pointer, &shell, &again, 300);
	press(pointer, &shell, &again, 300, BTN_BACK);
	assert(again.active && again.width == 816);
	shortcut(&shell, &again, true);
	assert(shell.active);
	click(pointer, &shell, &again, 300);
	assert(again.active);
	shortcut(&shell, &again, false);
	assert(again.width == 816);
	click(pointer, &shell, &again, 1150);
	assert(again.active);
	click(pointer, &shell, &again, 390);
	assert(shell.active && !again.active);
	struct window focus = {.width = 950, .height = 540};
	open_window(&focus, "focus");
	settle(&shell, &focus);
	focus.defer_inactive = true;
	shortcut(&shell, &focus, true);
	assert(focus.deferred && !focus.active && focus.width == 816);
	click(pointer, &shell, &focus, 300);
	assert(focus.active && focus.width == 816);
	focus.defer_inactive = false;
	shortcut(&shell, &focus, false);
	assert(focus.width == 950 && focus.height == 540);

	/* After chat has given back the special state, leaving that state
	 * must still recover the floating geometry from before chat. */
	for (int i = 0; i < 2; ++i) {
		struct window normal = {.width = 940, .height = 540};
		open_window(&normal, i ? "full" : "max");
		settle(&shell, &normal);
		press(pointer, &shell, &normal, 600, BTN_FORWARD);
		if (i) {
			xdg_toplevel_set_fullscreen(normal.top, NULL);
		} else {
			xdg_toplevel_set_maximized(normal.top);
		}
		settle(&shell, &normal);
		assert(normal.width == 1280);
		shortcut(&shell, &normal, true);
		assert(!normal.fullscreen && !normal.maximized && normal.width == 816);
		shortcut(&shell, &normal, false);
		assert(normal.width == 1280 && (i ? normal.fullscreen : normal.maximized));
		if (i) {
			xdg_toplevel_unset_fullscreen(normal.top);
		} else {
			xdg_toplevel_unset_maximized(normal.top);
		}
		settle(&shell, &normal);
		assert(normal.width == 940 && normal.height == 540);
		click(pointer, &shell, &normal, 70);
		assert(normal.active);
		click(pointer, &shell, &normal, 60);
		assert(shell.active && !normal.active);
	}
	puts("chat placement passed");
	return 0;
}
