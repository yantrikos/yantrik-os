"""Which of its tools the Mind is shown: the everyday ones always, the rest once the chat needs them (#2058).

The bridge publishes 40 tools in 32,000 characters, and they went out with every request: slow on a model at home, and more than
an account of 8,000 tokens a minute takes. The Mind now starts the bridge in few words (`YOS_MCP_BRIEF`, as Pi does), and the
tools that everyday requests never use stand in groups (`GROUPS`). A group joins the list for the rest of the chat when the
person's words name the thing, when the Mind called one of its tools, or when it asked with `more_tools`.

This is about what is described, never about what is allowed: a call of a tool that is not on the list still goes to the desktop,
which judges it as ever. Some providers refuse such a call themselves (Groq: "which was not in request.tools"): that counts as
the Mind asking with `more_tools` for the tool's group (`refused`). A tool that stands in no group is always shown, so a new one is never
hidden by this file.
"""

from __future__ import annotations

import re
from typing import Any, Dict, List, Optional, Set, Tuple

MORE = "more_tools"

# Group → (what it is for, the words of the person that bring it, its tools).
GROUPS: Dict[str, Tuple[str, str, Tuple[str, ...]]] = {
    "web": ("read, click and type in the browser",
            r"https?://|\bwww\.|\b(web ?(site|page)s?|browser|web|online|tabs?)\b",
            ("web_read", "web_text", "web_console", "web_screenshot", "web_find", "web_click", "web_type", "web_press", "web_context_click",
             "web_drag", "web_key", "web_select", "web_scroll", "web_back", "web_tabs", "web_tab", "web_wait", "web_dialog", "web_commit",
             "web_listen")),
    "minds": ("give work to another mind or a role, and follow it",
              r"\b(agents?|hermes|deepseek|claude|codex|openclaw|(an)?other minds?|hand (it|this|that) (over|off)|reviewer)\b",
              ("new_agent", "send_to_agent", "stop_agent", "read_agent", "hand_off")),
    "running": ("type into, or stop, a command that is still running", r"\b(still running|keeps? running|ctrl-?c|kill (it|the command)|stop (it|the command)|cancel (it|the command))\b",
                ("command_input", "command_kill")),
    "workshop": ("a private folder of your own to build in, sealed, without a card for each command", r"\bworkshop\b",
                 ("run_sealed_command", "workshop_request", "workshop_show", "workshop_save")),
    "reach": ("run_command_with_reach, for a command that needs a hidden place such as ~/.ssh",
              r"\b(ssh|git push|push (it|this|that) to)\b|git@|~/\.",
              ("run_command_with_reach",)),
    "origin": ("memory_beliefs and memory_explain, for where something in memory came from",
               r"\bhow do you know\b|\bwhere did you (get|hear|read) (that|this|it)\b", ("memory_beliefs", "memory_explain")),
}
_GROUP_OF = {tool: group for group, (_, _, tools) in GROUPS.items() for tool in tools}
_BRINGS = {group: re.compile(words, re.I) for group, (_, words, _) in GROUPS.items()}
_HIDDEN = re.compile(r"\b(%s)\b" % "|".join(sorted(_GROUP_OF, key=len, reverse=True)))
# This one is always shown, and calling it brings the rest of its group.
_LEADS = {"web_go": "web"}


def _name(tool: Dict[str, Any]) -> str:
    return str((tool.get("function") or {}).get("name") or "")


class Lean:
    """What one chat is shown."""

    def __init__(self) -> None:
        self._open: Set[str] = set()
        self._there: Tuple[str, ...] = tuple(GROUPS)

    def new_chat(self) -> None:
        self._open = set()

    def opened(self) -> frozenset:
        """The groups that are on the list now."""
        return frozenset(self._open)

    def heard(self, words: str) -> None:
        """What was just asked: a group it names is there from the first step, so no step is spent on asking for it."""
        self._open.update(group for group, brings in _BRINGS.items() if brings.search(words))

    def called(self, tool: str) -> None:
        group = _LEADS.get(tool) or _GROUP_OF.get(tool)
        if group:
            self._open.add(group)

    def told(self, words: str) -> None:
        """What a command answered: the desktop's hint there names the tool that would see a hidden place."""
        self._open.update(_GROUP_OF[tool] for tool in _HIDDEN.findall(words))

    def refused(self, words: str) -> str:
        """A provider's refusal: the group to ask for, when it was of a tool that is not on the list."""
        for tool in _HIDDEN.findall(words):
            if _GROUP_OF[tool] in self._there and _GROUP_OF[tool] not in self._open:
                return _GROUP_OF[tool]
        return ""

    def shown(self, schemas: List[Dict[str, Any]]) -> List[Dict[str, Any]]:
        """`schemas` as this step sends them. The everyday ones stand first and never move, so what a server keeps of them holds."""
        names = {_name(s) for s in schemas}
        self._there = tuple(g for g, (_, _, tools) in GROUPS.items() if names.intersection(tools))
        always = [s for s in schemas if _name(s) not in _GROUP_OF]
        more = [self._more()] if self._there else []
        return always + more + [s for g in GROUPS if g in self._open for s in schemas if _GROUP_OF.get(_name(s)) == g]

    def _more(self) -> Dict[str, Any]:
        what = "; ".join("`%s`: %s" % (g, GROUPS[g][0]) for g in self._there)
        return {"type": "function", "function": {
            "name": MORE, "description": "Tools of yours that are not on this list, also where a text names one. They join it from your next step on. %s." % what,
            "parameters": {"type": "object", "properties": {"group": {"type": "string", "enum": list(self._there)}}, "required": ["group"]}}}

    def more(self, arguments: Optional[Dict[str, Any]]) -> Tuple[str, bool]:
        """The answer to a call of `more_tools`: (text, is_error)."""
        group = str((arguments or {}).get("group") or "").strip().lower()
        if group not in self._there:
            return "There is no such group. The groups are: %s." % ", ".join(self._there), True
        self._open.add(group)
        return "These are on your list now: %s." % ", ".join(GROUPS[group][2]), False
