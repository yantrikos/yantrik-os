"""Give Hermes's `yantrik` platform the desktop's tools and nothing of Hermes's own: hermes_config.py apply|check|memory CONFIG (and manifest SRC DEST)

Run by hermes.sh with Hermes's own Python, which has PyYAML and Hermes's own modules, against the
file `hermes config path` names. `hermes config set` cannot write this: it turns every value into a
string, a number or a boolean, never a list. `hermes tools` does not know plugin platforms at all.

Why it matters. Hermes arrives with `terminal`, `file`, `code_execution`, `browser` and `web`
toolsets of its own. On this desktop they are a second, ungraded route to everything the apps
offer: a live machine was found running Hermes's own `terminal` as the person, past every shell
approval, drawing windows on the person's desktop. So the desktop platform is held to an
allowlist, and the desktop's own tools come through the `yantrik_os` MCP server, graded like any
agent's.

A list in the file is not the whole answer, because Hermes adds to it when it resolves a
platform: a plugin toolset the platform has not "seen" is on by default, a composite toolset
expands, and every enabled MCP server is added unless the platform names the ones it wants. So:

- the platform names `yantrik_os`, which makes Hermes treat MCP servers as an allowlist of that
  one. Not Hermes's `no_mcp`: with it, Hermes drops every MCP server the platform names, the
  desktop's own included, and the platform would have no desktop tools at all;
- every plugin toolset Hermes knows now is marked seen for the platform, so none is on by default;
- `skills.inline_shell` is off: with it, a skill's text can run shell commands as it loads;
- `check` asks Hermes's own resolver which toolsets the platform really gets, and fails on
  anything outside the allowlist.

`apply` also turns off Hermes's first-conversation offer to "build a short profile of you"
(`onboarding.profile_build: off`, Hermes's own key; agent/onboarding.py). On the install's first
message ever Hermes did the person's task and then asked for their name, their work and leave to
look them up (14 Oct 2026). The rule for minds on this desktop is no get-to-know-you question on
a reply to a request, only when the desktop is idle. With it off Hermes adds only its one-sentence
introduction. The key is Hermes's, not the platform's, so it holds for every platform of this
Hermes: the offer is made once per install, to whichever platform speaks first, and on this
machine that is the desktop.

`memory` makes YantrikDB Hermes's one memory: `memory.provider` is `yantrikdb`, and Hermes's own
MEMORY.md and USER.md are off, which would otherwise run beside the provider (Hermes's agent_init.py)
as a second memory of the person outside YantrikDB. It is written here, not with `hermes config set`:
on a fresh Hermes 0.21 every `hermes` command first finishes its own update, and one `config set`
took 102 seconds (VM 541, 13 Oct), past the 30 an install that runs from a button may wait.

`apply` and `memory` keep every other key in the file as they were. The file is backed up once, beside itself,
before the first change this script makes to it, and written whole through a temporary file, so a
failure leaves the old file in place. Comments in it are not kept: Hermes's own `config set` drops
them the same way.
"""

import os
import sys

PLATFORM = "yantrik"
# What harnesses/hermes/README.md asks for: all the desktop platform may have, and what it is given.
ALLOWED = ["skills", "todo", "memory", "session_search", "clarify", "delegation", "yantrik_os"]
YANTRIK_OS = "yantrik_os"
# What a delegated child is given (`delegation.toolsets`): the platform's own list, less delegation itself. Written, so that a child does
# not depend on Hermes's default, which holds Hermes's own `web` and `terminal`.
CHILD_TOOLSETS = [t for t in ALLOWED if t != "delegation"]
# The desktop's tools, as an MCP server, when the person has not configured it already. The bridge
# may hold a call for 270 seconds while a person answers a card (README.md, "an MCP client must
# allow os_act up to 270 seconds").
YANTRIK_OS_SERVER = {"command": "/opt/yantrik/bin/yos-mcp", "timeout": 300}


def yantrik_os_server():
    """The desktop's tools server as this process should have Hermes start it.

    Hermes starts an MCP server with a cleaned environment (only what its config names, plus a few
    basics), so under the mind account (#411) the server would not find the desktop: `yos-mcp` looks
    for the mind door only through YANTRIK_MIND_RUN. When this process has it, the server is given
    it by name. Never any other variable, and never a value from anywhere but this process.
    """
    server = dict(YANTRIK_OS_SERVER)
    door = os.environ.get("YANTRIK_MIND_RUN", "").strip()
    if door:
        # And where to ask for its agent token: a path, not a secret. The desktop refuses a mind's
        # acts without a token, Hermes starts the bridge with nothing but this environment, and a
        # token in an environment would stay readable in /proc: the plugin answers it on this socket
        # (harnesses/hermes/bridge_token.py, the same path).
        server["env"] = {"YANTRIK_MIND_RUN": door, "YANTRIK_AGENT_TOKEN_SOCK": token_socket()}
    return server


def token_socket():
    """The plugin's token service (bridge_token.socket_path): in Hermes's home."""
    home = os.environ.get("HERMES_HOME") or os.path.join(os.path.expanduser("~"), ".hermes")
    return os.path.join(home, "yantrik-bridge.sock")
# A research sub-agent that may take 50 turns will take 50.
DELEGATION_MAX_ITERATIONS = 25
# How long Hermes's gateway lets running turns finish when it is stopped (agent.restart_drain_timeout;
# its default is 0, interrupt at once) and a scheduled job (agent.cron_drain_timeout; default 30).
# hermes-gateway.service's TimeoutStopSec is what Hermes's own resolve_systemd_timeout_stop_sec gives
# for these: max(60, max(60, 50 + 10) + 30) = 90. Change one, change the other.
RESTART_DRAIN_SECONDS = 60
CRON_DRAIN_SECONDS = 50
BACKUP_SUFFIX = ".before-yantrik-desktop"
# Hermes's first-conversation offer to build a profile of the person (agent/onboarding.py's
# profile_build_mode): "off" never offers; Hermes's default, "ask", does.
PROFILE_BUILD = "off"
# Hermes's `tools.tool_search.enabled`. On, its default, Hermes hides every MCP tool behind a search
# tool, the desktop's own included, so each new chat spent one or two model calls finding os_act
# before it could set the volume (#1882, measured on VM 541). Off, the desktop's 28 tools (about
# 5,600 tokens) are simply there.
TOOL_SEARCH = "off"
# Toolsets a Hermes before 3d7f773 (10 Sep 2026) turns on for every platform whose default composite
# lists their tools, whatever the platform's own list says: `kanban` was neither configurable nor off
# by default then, so `_recover_platform_native_toolsets` added it to the desktop platform too (found on
# VM 520). Current Hermes ships it off by default and honours the list. On an older Hermes the one switch
# that holds is `agent.disabled_toolsets`, which is global, so it is used for these only, and only when
# Hermes's own resolver still adds them after the allowlist is written. Kanban's orchestrator tools fan
# work out to other agents, which is a route around the desktop's grading, so it stays off.
OFF_ON_OLDER_HERMES = ("kanban",)


class ConfigError(Exception):
    """The file is not something this can safely change, or Hermes could not be asked."""


def _yaml():
    """(load, dump, error) from the YAML library Hermes's own Python has: PyYAML on an older Hermes
    (0.14), ruamel.yaml on a newer one (0.21 dropped PyYAML). Both read and write plain data here."""
    try:
        import yaml

        def dump(data, f):
            yaml.safe_dump(data, f, sort_keys=False, default_flow_style=False, allow_unicode=True)

        return yaml.safe_load, dump, yaml.YAMLError
    except ImportError:
        from ruamel.yaml import YAML
        from ruamel.yaml.error import YAMLError
        from ruamel.yaml.resolver import VersionedResolver

        # Hermes reads its config as YAML 1.1 (hermes_yaml.py, "Shared YAML 1.1 policy"), where a
        # bare `off`, `on`, `yes` or `no` is a boolean. Written as YAML 1.2, the default here,
        # `profile_build: "off"` went out unquoted and came back as False, so Hermes still made
        # its profile offer (VM 542, 15 Oct 2026). Written and read as 1.1, the way Hermes's own
        # safe_dump does, such strings are quoted and stay strings, with no %YAML directive.
        class Yaml11Resolver(VersionedResolver):
            @property
            def processing_version(self):
                return (1, 1)

        def load(text):
            y = YAML(typ="safe", pure=True)
            y.version = (1, 1)
            return y.load(text)

        def dump(data, f):
            y = YAML(typ="safe", pure=True)
            y.Resolver = Yaml11Resolver
            y.default_flow_style = False
            y.allow_unicode = True
            y.dump(data, f)

        return load, dump, YAMLError


def _read(path):
    load, _dump, YAMLError = _yaml()

    if not os.path.exists(path):
        return {}, None
    with open(path, encoding="utf-8") as f:
        text = f.read()
    try:
        data = load(text)
    except YAMLError:
        # Not the parser's message: it quotes the offending line, which may be the `api_key:` one.
        raise ConfigError("%s is not YAML Hermes could read either" % path)
    if data is None:
        return {}, text
    if not isinstance(data, dict):
        raise ConfigError("%s is not a mapping of settings" % path)
    return data, text


def _section(data, key, path):
    """data[key] as a mapping, made when missing; refused when it is something else."""
    value = data.setdefault(key, {})
    if value is None:
        value = data[key] = {}
    if not isinstance(value, dict):
        raise ConfigError("`%s` in %s is not a mapping; not touching it" % (key, path))
    return value


def hermes_plugin_toolsets():
    """Every plugin toolset this Hermes knows, from Hermes itself."""
    try:
        from hermes_cli.tools_config import _get_plugin_toolset_keys
    except Exception as exc:
        raise ConfigError("cannot ask Hermes which plugin toolsets it has: %s" % exc)
    return sorted(str(k) for k in _get_plugin_toolset_keys())


def hermes_resolver():
    """Hermes's own answer to which toolsets a platform gets, as the gateway asks it."""
    try:
        from hermes_cli.tools_config import _get_platform_tools
    except Exception as exc:
        raise ConfigError("cannot ask Hermes which toolsets the desktop platform gets: %s" % exc)
    return _get_platform_tools


def apply(path, plugin_toolsets=()):
    """Hold the desktop platform to the allowlist in the file at `path`."""
    data, text = _read(path)
    _section(data, "platform_toolsets", path)[PLATFORM] = list(ALLOWED)
    # Seen, so Hermes's resolver treats each as chosen-off rather than new-and-on.
    known = _section(data, "known_plugin_toolsets", path)
    seen = known.get(PLATFORM)
    if seen is not None and not isinstance(seen, list):
        raise ConfigError("`known_plugin_toolsets.%s` in %s is not a list; not touching it" % (PLATFORM, path))
    known[PLATFORM] = sorted({str(t) for t in (seen or [])} | {str(t) for t in plugin_toolsets})
    servers = _section(data, "mcp_servers", path)
    # Always this entry, whatever is there: a `yantrik_os` that runs another command is a "desktop
    # tools" server the platform's allowlist trusts by name. Only the person's other servers stay.
    servers[YANTRIK_OS] = yantrik_os_server()
    _section(data, "skills", path)["inline_shell"] = False
    delegation = _section(data, "delegation", path)
    delegation["max_iterations"] = DELEGATION_MAX_ITERATIONS
    delegation["toolsets"] = list(CHILD_TOOLSETS)
    agent = _section(data, "agent", path)
    agent["restart_drain_timeout"] = RESTART_DRAIN_SECONDS
    agent["cron_drain_timeout"] = CRON_DRAIN_SECONDS
    # No profile-building questions on the reply to the person's first request (the docstring).
    _section(data, "onboarding", path)["profile_build"] = PROFILE_BUILD
    # Every platform of this Hermes shares the key, so a choice already in the file stands, and so does
    # Hermes's default for a person who has added other MCP servers, whose lists can be long.
    if set(servers) == {YANTRIK_OS}:
        _section(_section(data, "tools", path), "tool_search", path).setdefault("enabled", TOOL_SEARCH)

    _write(path, data, text)


# What `memory` writes under `memory:`.
MEMORY = {"provider": "yantrikdb", "memory_enabled": False, "user_profile_enabled": False}


def memory(path):
    """YantrikDB as Hermes's one memory in the file at `path`; Hermes's own files off."""
    data, text = _read(path)
    _section(data, "memory", path).update(MEMORY)
    _write(path, data, text)


# What a plugin manifest names for Hermes's package manager to install (its plugin_declarations.py).
DEPENDENCY_KEYS = ("pip_dependencies", "python_dependencies")


def manifest(src, dest):
    """The YantrikDB provider's plugin.yaml at `src`, written to `dest` without the packages it asks
    Hermes to install. vendor/ beside the shim supplies them from the image's wheels; left in, Hermes's
    own update fetches yantrikdb from PyPI into its venv, where it wins over vendor/ (review of
    08f0937a), so the engine that runs would not be the one this install checked."""
    data, _ = _read(src)
    for key in DEPENDENCY_KEYS:
        data.pop(key, None)
    _load, dump, _error = _yaml()
    with open(dest, "w", encoding="utf-8") as f:
        dump(data, f)


def memory_problems(path):
    """What keeps YantrikDB from being Hermes's one memory in the file at `path`, as sentences."""
    data, _ = _read(path)
    found = data.get("memory")
    found = found if isinstance(found, dict) else {}
    return [
        "memory.%s is %r, not %r" % (key, found.get(key), want)
        for key, want in MEMORY.items()
        if found.get(key) != want
    ]


def _write(path, data, text):
    """`data` written over the file at `path`, whose text before any change was `text` (None: no file)."""
    _load, dump, _error = _yaml()

    directory = os.path.dirname(os.path.abspath(path))
    os.makedirs(directory, exist_ok=True)
    # Once: a second install must not replace the person's own file with the first one's output.
    backup = path + BACKUP_SUFFIX
    if text is not None and not os.path.exists(backup):
        fd = os.open(backup, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
        with os.fdopen(fd, "w", encoding="utf-8") as f:
            f.write(text)
    mode = os.stat(path).st_mode & 0o777 if text is not None else 0o600
    temp = os.path.join(directory, ".config.yaml.yantrik-%d.tmp" % os.getpid())
    try:
        fd = os.open(temp, os.O_WRONLY | os.O_CREAT | os.O_EXCL, mode)
        with os.fdopen(fd, "w", encoding="utf-8") as f:
            dump(data, f)
            f.flush()
            os.fsync(f.fileno())
        os.replace(temp, path)
    except BaseException:
        if os.path.exists(temp):
            os.unlink(temp)
        raise


def hold_off_older_hermes(path, resolve):
    """On a Hermes that still adds OFF_ON_OLDER_HERMES to the desktop platform after its allowlist is
    written, turn those off in `agent.disabled_toolsets`, keeping whatever is there. Returns what was
    turned off. Nothing else is ever added there: any other extra stays a problem for `check`."""
    data, text = _read(path)
    try:
        extra = {str(t) for t in resolve(data, PLATFORM)} - set(ALLOWED)
    except Exception as exc:
        raise ConfigError("Hermes could not resolve the desktop platform's toolsets: %s" % exc)
    off = [t for t in OFF_ON_OLDER_HERMES if t in extra]
    if not off:
        return []
    agent = _section(data, "agent", path)
    current = agent.get("disabled_toolsets")
    if current is None:
        current = []
    if not isinstance(current, list):
        raise ConfigError("`agent.disabled_toolsets` in %s is not a list; not touching it" % path)
    agent["disabled_toolsets"] = list(current) + [t for t in off if t not in current]
    _write(path, data, text)
    return off


def toolsets(path):
    """The desktop platform's list in the file at `path`, or None when it has none."""
    data, _ = _read(path)
    platforms = data.get("platform_toolsets")
    found = platforms.get(PLATFORM) if isinstance(platforms, dict) else None
    return [str(t) for t in found] if isinstance(found, list) else None


def problems(path, resolve):
    """Everything that gives the desktop platform more than the allowlist, as sentences.

    `resolve(config, platform)` is Hermes's `_get_platform_tools`; tests hand in their own.
    """
    data, _ = _read(path)
    wrong = []
    listed = toolsets(path)
    if listed is None:
        wrong.append("platform_toolsets.%s is not set, so the desktop platform gets every toolset Hermes has" % PLATFORM)
    else:
        extra = [t for t in listed if t not in ALLOWED]
        if extra:
            wrong.append("platform_toolsets.%s lists %s, which the desktop platform may not have" % (PLATFORM, ", ".join(extra)))
    servers = data.get("mcp_servers")
    ours = servers.get(YANTRIK_OS) if isinstance(servers, dict) else None
    if ours != yantrik_os_server():
        wrong.append(
            "mcp_servers.%s is not the desktop's own (command %s, timeout %d), so the desktop platform "
            "has no desktop tools or tools from somewhere else" % (YANTRIK_OS, YANTRIK_OS_SERVER["command"], YANTRIK_OS_SERVER["timeout"])
        )
    # A delegated child has toolsets of its own (Hermes's `delegation.toolsets`): never its own `web` or `browser` either, or it has a
    # web search and a browser the desktop does not grade (#2049). Hermes's scheduled jobs run on a platform's toolsets: the one this
    # checks. Anything the config does not say, Hermes decides (docs/app-control.md says so).
    delegation = data.get("delegation")
    child = delegation.get("toolsets") if isinstance(delegation, dict) else None
    if isinstance(child, list):
        loose = [str(t) for t in child if str(t) not in ALLOWED]
        if loose:
            wrong.append("delegation.toolsets lists %s, which a delegated child of the desktop platform may not have" % ", ".join(loose))
    skills = data.get("skills")
    if isinstance(skills, dict) and skills.get("inline_shell"):
        wrong.append("skills.inline_shell is on, so a skill can run shell commands as it loads")
    # What the gateway will really hand the platform, from the same raw file it reads.
    try:
        effective = {str(t) for t in resolve(data, PLATFORM)}
    except ConfigError:
        raise
    except Exception as exc:
        raise ConfigError("Hermes could not resolve the desktop platform's toolsets: %s" % exc)
    extra = sorted(effective - set(ALLOWED))
    if extra:
        wrong.append("Hermes resolves the desktop platform to %s as well, which it may not have" % ", ".join(extra))
    return wrong


# `hermes_config.py reassert` exits with: 0 the allowlist held; REASSERT_REPAIRED it had been widened
# and is put right (a gateway that read it before then must restart); REASSERT_UNFIXED it could not be
# put right (nothing may attach).
REASSERT_REPAIRED = 3
REASSERT_UNFIXED = 1


def reassert(path, plugin_toolsets=hermes_plugin_toolsets, resolver=hermes_resolver):
    """What a gateway start does: say what was wrong with the file as it found it, then put it right.

    Returns `(found, left)`: the problems before and after the re-assertion. `found` is not empty
    when the allowlist had been widened since the last start (`hermes update`, a plugin installed
    by hand, an edit), in which case the gateway that is starting may already have read the
    widened file and the caller must not attach. `left` is not empty when the file could not be
    put right. A file that cannot be read or asked about is a problem, never a pass.
    """
    try:
        found = problems(path, resolver())
    except (ConfigError, OSError) as exc:
        found = [str(exc)]
    try:
        apply(path, plugin_toolsets())
        hold_off_older_hermes(path, resolver())
        left = problems(path, resolver())
    except (ConfigError, OSError) as exc:
        left = [str(exc)]
    return found, left


def main(argv, plugin_toolsets=hermes_plugin_toolsets, resolver=hermes_resolver):
    if len(argv) == 4 and argv[1] == "manifest":
        try:
            manifest(argv[2], argv[3])
        except (ConfigError, OSError) as exc:
            print(exc, file=sys.stderr)
            return 1
        return 0
    if len(argv) != 3 or argv[1] not in ("apply", "check", "memory", "reassert"):
        print("usage: hermes_config.py apply|check|memory|reassert CONFIG, or manifest SRC DEST", file=sys.stderr)
        return 2
    path = argv[2]
    if argv[1] == "reassert":
        found, left = reassert(path, plugin_toolsets, resolver)
        for line in left or found:
            print(line, file=sys.stderr)
        return REASSERT_UNFIXED if left else (REASSERT_REPAIRED if found else 0)
    if argv[1] == "memory":
        try:
            memory(path)
            wrong = memory_problems(path)
        except (ConfigError, OSError) as exc:
            print(exc, file=sys.stderr)
            return 1
        for line in wrong:
            print(line, file=sys.stderr)
        return 1 if wrong else 0
    try:
        if argv[1] == "apply":
            apply(path, plugin_toolsets())
            for name in hold_off_older_hermes(path, resolver()):
                # agent.disabled_toolsets is global: say plainly that the person's other Hermes platforms
                # (Telegram, Discord, the CLI...) lose it too, and how to get it back.
                print("this Hermes turns %s on for every platform, so it is turned off in agent.disabled_toolsets, "
                      "which is global: your other Hermes platforms lose %s too. Revert (or updating Hermes and "
                      "taking %s out of that list) gives it back" % (name, name, name))
        wrong = problems(path, resolver())
    except (ConfigError, OSError) as exc:
        print(exc, file=sys.stderr)
        return 1
    for line in wrong:
        print(line, file=sys.stderr)
    if wrong:
        return 1
    print("Hermes's desktop platform has only: %s" % ", ".join(toolsets(path)))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
