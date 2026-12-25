// Types real evdev key codes through zwp_virtual_keyboard_v1, with the standard us keymap, so
// that a compositor nested in another sees the same codes a keyboard would send (wtype makes
// its own keymap and codes, which a nested labwc reads with its own keymap and gets wrong).
// Used by voice-key.sh (#1952). Arguments, run in order on $WAYLAND_DISPLAY:
//
//   down KEY | up KEY    press or release a key: a name (logo, shift, ctrl, space, x) or an evdev code
//   sleep MS             wait, with the keyboard still there
//
// A virtual keyboard's key requests do not move the compositor's modifier state (wlroots leaves
// that to the client), so a modifier's press or release is followed by a `modifiers` request,
// as a real keyboard's would be by the compositor.
//
// The keyboard exists from the start to the end of the run, so `sleep 3600000` alone is a
// keyboard that stays (the outer compositor then offers its seat a keyboard from the beginning).
#define _GNU_SOURCE
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <time.h>
#include <unistd.h>
#include <wayland-client.h>
#include <xkbcommon/xkbcommon.h>
#include "virtual-keyboard-unstable-v1-client-protocol.h"

static struct wl_seat *seat;
static struct zwp_virtual_keyboard_manager_v1 *manager;

static void
global(void *data, struct wl_registry *registry, uint32_t name, const char *interface,
		uint32_t version)
{
	if (strcmp(interface, "wl_seat") == 0 && !seat) {
		seat = wl_registry_bind(registry, name, &wl_seat_interface, 1);
	} else if (strcmp(interface, "zwp_virtual_keyboard_manager_v1") == 0) {
		manager = wl_registry_bind(registry, name, &zwp_virtual_keyboard_manager_v1_interface, 1);
	}
}

static void
global_remove(void *data, struct wl_registry *registry, uint32_t name)
{
}

static const struct wl_registry_listener registry_listener = { global, global_remove };

static uint32_t
now_ms(void)
{
	struct timespec ts;
	clock_gettime(CLOCK_MONOTONIC, &ts);
	return (uint32_t)(ts.tv_sec * 1000 + ts.tv_nsec / 1000000);
}

/* The modifier a key is, as the mask of the keymap in use, or 0 */
static uint32_t
mask_of(struct xkb_keymap *keymap, uint32_t code)
{
	const char *name = code == 125 ? XKB_MOD_NAME_LOGO : code == 42 ? XKB_MOD_NAME_SHIFT
		: code == 29 ? XKB_MOD_NAME_CTRL : NULL;
	if (!name) {
		return 0;
	}
	xkb_mod_index_t index = xkb_keymap_mod_get_index(keymap, name);
	return index == XKB_MOD_INVALID ? 0 : 1u << index;
}

static uint32_t
code_of(const char *s)
{
	static const struct { const char *name; uint32_t code; } names[] = {
		{ "logo", 125 }, { "shift", 42 }, { "ctrl", 29 }, { "space", 57 }, { "x", 45 },
	};
	for (size_t i = 0; i < sizeof(names) / sizeof(names[0]); i++) {
		if (strcmp(s, names[i].name) == 0) {
			return names[i].code;
		}
	}
	return (uint32_t)atoi(s);
}

int
main(int argc, char **argv)
{
	struct wl_display *dpy = wl_display_connect(NULL);
	if (!dpy) {
		fprintf(stderr, "voice-keys: no display\n");
		return 1;
	}
	struct wl_registry *registry = wl_display_get_registry(dpy);
	wl_registry_add_listener(registry, &registry_listener, NULL);
	wl_display_roundtrip(dpy);
	if (!seat || !manager) {
		fprintf(stderr, "voice-keys: no seat or no virtual keyboard manager\n");
		return 1;
	}
	struct zwp_virtual_keyboard_v1 *kb = zwp_virtual_keyboard_manager_v1_create_virtual_keyboard(
		manager, seat);

	struct xkb_context *ctx = xkb_context_new(XKB_CONTEXT_NO_FLAGS);
	struct xkb_rule_names names = { 0 };
	struct xkb_keymap *keymap = xkb_keymap_new_from_names(ctx, &names, XKB_KEYMAP_COMPILE_NO_FLAGS);
	if (!keymap) {
		fprintf(stderr, "voice-keys: no keymap\n");
		return 1;
	}
	char *text = xkb_keymap_get_as_string(keymap, XKB_KEYMAP_FORMAT_TEXT_V1);
	size_t size = strlen(text) + 1;
	int fd = memfd_create("keymap", 0);
	if (fd < 0 || ftruncate(fd, (off_t)size) < 0) {
		return 1;
	}
	void *map = mmap(NULL, size, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0);
	memcpy(map, text, size);
	munmap(map, size);
	zwp_virtual_keyboard_v1_keymap(kb, WL_KEYBOARD_KEYMAP_FORMAT_XKB_V1, fd, (uint32_t)size);
	wl_display_roundtrip(dpy);

	uint32_t depressed = 0;
	for (int i = 1; i < argc; i++) {
		if (strcmp(argv[i], "sleep") == 0 && i + 1 < argc) {
			wl_display_flush(dpy);
			usleep((useconds_t)atoi(argv[++i]) * 1000);
		} else if ((strcmp(argv[i], "down") == 0 || strcmp(argv[i], "up") == 0) && i + 1 < argc) {
			uint32_t state = strcmp(argv[i], "down") == 0 ? WL_KEYBOARD_KEY_STATE_PRESSED
				: WL_KEYBOARD_KEY_STATE_RELEASED;
			uint32_t code = code_of(argv[++i]);
			zwp_virtual_keyboard_v1_key(kb, now_ms(), code, state);
			uint32_t mask = mask_of(keymap, code);
			if (mask) {
				depressed = state == WL_KEYBOARD_KEY_STATE_PRESSED ? depressed | mask
					: depressed & ~mask;
				zwp_virtual_keyboard_v1_modifiers(kb, depressed, 0, 0, 0);
			}
			wl_display_flush(dpy);
		} else {
			fprintf(stderr, "voice-keys: what is '%s'\n", argv[i]);
			return 2;
		}
	}
	wl_display_roundtrip(dpy);
	zwp_virtual_keyboard_v1_destroy(kb);
	wl_display_roundtrip(dpy);
	return 0;
}
