# Changed by Fridae: this file is not Meta's. The kit's own executor runs shell commands and reads and writes files for Muse;
# none of that is part of Fridae. The kit's service only needs these two names.
from __future__ import annotations

import contextvars

ADMITTED: contextvars.ContextVar = contextvars.ContextVar("admitted", default=None)


class Executor:
    """Offers nothing and runs nothing."""

    def specs(self, **_: object) -> dict:
        return {}

    def run(self, name: str, params: dict, timeout_ms: int | None = None) -> dict:
        return {"ok": False, "error": "There is no such command."}
