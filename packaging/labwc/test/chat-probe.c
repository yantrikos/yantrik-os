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

struct window {
	struct wl_display *display;
	struct wl_compositor *compositor;
	struct wl_shm *shm;
	struct wl_surface *surface;
	struct xdg_wm_base *wm;
	struct zyantrik_launch_origin_v1 *origin;
	int width, height, color;
	bool active;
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
	} else if (!strcmp(type, "zyantrik_launch_origin_v1") && version >= 4) {
		w->origin = wl_registry_bind(registry, id, &zyantrik_launch_origin_v1_interface, 4);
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
	uint32_t *state;
	wl_array_for_each(state, states) {
		w->active |= *state == XDG_TOPLEVEL_STATE_ACTIVATED;
	}
	if (width > 0 && height > 0) {
		w->width = width;
		w->height = height;
	}
}

static void
draw(void *data, struct xdg_surface *surface, uint32_t serial)
{
	struct window *w = data;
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
	w->display = wl_display_connect(NULL);
	assert(w->display);
	struct wl_registry *registry = wl_display_get_registry(w->display);
	wl_registry_add_listener(registry, &registry_listener, w);
	assert(wl_display_roundtrip(w->display) >= 0);
	assert(w->wm && w->compositor && w->shm);
	xdg_wm_base_add_listener(w->wm, &wm_listener, w);
	w->surface = wl_compositor_create_surface(w->compositor);
	struct xdg_surface *surface = xdg_wm_base_get_xdg_surface(w->wm, w->surface);
	xdg_surface_add_listener(surface, &surface_listener, w);
	struct xdg_toplevel *top = xdg_surface_get_toplevel(surface);
	xdg_toplevel_add_listener(top, &top_listener, w);
	xdg_toplevel_set_app_id(top, name);
	xdg_toplevel_set_title(top, name);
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

int main(void)
{
	struct window shell = {.width = 1280, .height = 720, .color = 0x123456};
	struct window note = {.width = 1100, .height = 640, .color = 0x654321};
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
	open_window(&dock, "yantrik-notes");
	settle(&shell, &dock);
	printf("dock launch active %d, width %d\n", dock.active, dock.width);
	assert(!dock.origin && !shell.active && dock.active && dock.width > note.width);
	puts("chat placement passed");
	return 0;
}
