// A test client for zyantrik_launch_origin_v1's voice events (#1952). labwc starts it as the
// startup command (labwc -s /path/voice-probe), so it holds the one trusted connection. It binds
// the global at $VOICE_PROBE_VERSION (default 3; 2 behaves as an older shell) and logs one line
// per event to $VOICE_PROBE_LOG (default /tmp/voice-probe.log), flushed at once:
//
//   bound v3            the version it got
//   voice_down <ms>     the key went down (version 3)
//   voice_up <ms>       the key came up (version 3)
//   voice <ms>          the one event of version 2, at the release
//   closed              the compositor went away
//
// <ms> is the low 32 bits of CLOCK_MONOTONIC in milliseconds, as sent. Started by hand (not by
// labwc) it logs that the global was not offered.
#define _GNU_SOURCE
#include <errno.h>
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <wayland-client.h>
#include "yantrik-launch-origin-unstable-v1-client-protocol.h"

static FILE *out;
static struct zyantrik_launch_origin_v1 *origin;
static uint32_t want = 3;

static void
logf_(const char *fmt, ...)
{
	va_list ap;
	va_start(ap, fmt);
	vfprintf(out, fmt, ap);
	va_end(ap);
	fputc('\n', out);
	fflush(out);
}

static void
accepted(void *data, struct zyantrik_launch_origin_v1 *o, uint32_t serial)
{
}

static void
refused(void *data, struct zyantrik_launch_origin_v1 *o, uint32_t serial, uint32_t reason)
{
}

static void
voice(void *data, struct zyantrik_launch_origin_v1 *o, uint32_t ms)
{
	logf_("voice %u", ms);
}

static void
voice_down(void *data, struct zyantrik_launch_origin_v1 *o, uint32_t ms)
{
	logf_("voice_down %u", ms);
}

static void
voice_up(void *data, struct zyantrik_launch_origin_v1 *o, uint32_t ms)
{
	logf_("voice_up %u", ms);
}

static const struct zyantrik_launch_origin_v1_listener listener = {
	.accepted = accepted,
	.refused = refused,
	.voice = voice,
	.voice_down = voice_down,
	.voice_up = voice_up,
};

static void
global(void *data, struct wl_registry *registry, uint32_t name, const char *interface,
		uint32_t version)
{
	if (strcmp(interface, zyantrik_launch_origin_v1_interface.name) != 0) {
		return;
	}
	uint32_t v = version < want ? version : want;
	origin = wl_registry_bind(registry, name, &zyantrik_launch_origin_v1_interface, v);
	zyantrik_launch_origin_v1_add_listener(origin, &listener, NULL);
	logf_("bound v%u", v);
}

static void
global_remove(void *data, struct wl_registry *registry, uint32_t name)
{
}

static const struct wl_registry_listener registry_listener = { global, global_remove };

int
main(void)
{
	const char *path = getenv("VOICE_PROBE_LOG");
	out = fopen(path ? path : "/tmp/voice-probe.log", "a");
	if (!out) {
		return 1;
	}
	const char *v = getenv("VOICE_PROBE_VERSION");
	if (v && atoi(v) > 0) {
		want = (uint32_t)atoi(v);
	}
	struct wl_display *dpy = wl_display_connect(NULL);
	if (!dpy) {
		logf_("no display");
		return 1;
	}
	struct wl_registry *registry = wl_display_get_registry(dpy);
	wl_registry_add_listener(registry, &registry_listener, NULL);
	wl_display_roundtrip(dpy);
	if (!origin) {
		logf_("not offered");
		return 0;
	}
	while (wl_display_dispatch(dpy) != -1) {
	}
	logf_("closed");
	return 0;
}
