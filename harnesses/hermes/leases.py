"""Only a live gateway run may transfer its lease. No prompt or credential on disk."""

import asyncio
import secrets

from . import desktop


def _generation(value):
    return isinstance(value, int) and not isinstance(value, bool) and value >= 1


class LeaseMixin:
    def _lease_resume(self):
        return [
            {"turn_id": int(run), "conversation": held["conversation"],
             "agent_token": held["agent_token"], "lease": held}
            for run, held in self._leases.items()
        ]

    async def _accept_leases(self, reply):
        self._lease_mode = reply.get("turn_leases") == 1
        accepted = {str(r["was"]): r for r in reply.get("resumed", [])}
        refused = []
        for run, old in list(self._leases.items()):
            grant = accepted.get(run, {})
            if (self._lease_mode and grant.get("turn_id") == int(run)
                    and grant.get("generation") == old["generation"] + 1 and grant.get("proof")):
                self._leases[run] = dict(old, session=self._session, generation=grant["generation"],
                                         proof=grant["proof"])
            else:
                refused.append(run)
                self._leases.pop(run, None)
        if refused:
            await self._stop_runs(refused)
        self._connected.set()

    async def _claim(self, offer):
        # Every offer needs a fresh round trip from this process. A receipt
        # lookup after an ambiguous write never returns the assignment again.
        claim = dict(offer, proof=secrets.token_hex(32))
        try:
            job = await self._call(desktop.POLL, {"session": self._session, "claim": claim}) or {}
        except desktop.HarnessError:
            receipt = await self._call(desktop.POLL, {"session": self._session, "claim_status": claim}) or {}
            if receipt.get("claimed") != offer["turn_id"] or not _generation(receipt.get("generation")):
                raise
            # The gateway never saw the prompt. Settle this claim by proof,
            # without creating a ledger entry or requesting the input again.
            await asyncio.to_thread(desktop.call, self._address, desktop.FAIL, {
                "session": self._session, "turn_id": offer["turn_id"],
                "lease": {"generation": receipt["generation"], "proof": claim["proof"]},
                "error": "The assignment was lost before Hermes received it.",
            })
            return {}
        if job.get("turn_id") is None:
            return job
        if job["turn_id"] != offer["turn_id"] or not _generation(job.get("generation")):
            raise desktop.HarnessError("unexpected claim receipt")
        run = str(job["turn_id"])
        if job["generation"] > 1:
            # A newer attempt of a run the cut put in the stopped set: it is claimed anew, so the
            # mark goes. Never cleared otherwise (a person's Stop of generation 1 keeps it).
            self._stopped.pop(run, None)
            self._stopped.pop(f"{run}.stop", None)
            # Its side remarks are the new attempt's, not the stopped one's.
            for chat_id, stopping in list(self._stopping.items()):
                if stopping == run:
                    del self._stopping[chat_id]
        self._leases[run] = {
            "session": self._session, "proof": claim["proof"], "generation": job["generation"],
            "agent_token": job["agent_token"], "conversation": job["conversation"],
        }
        return job

    async def _wait_for_holder(self, run):
        if run in self._leases and not self._session:
            try:
                await asyncio.wait_for(self._connected.wait(), timeout=30)
            except asyncio.TimeoutError:
                return False
            return run in self._leases
        return bool(self._session)

    async def _turn_call(self, method, params, timeout):
        run = str(params["turn_id"])
        held = self._leases.get(run)
        if held is None:
            raise desktop.HarnessError("the turn has ended")
        try:
            return await asyncio.to_thread(desktop.call, self._address, method,
                                           dict(params, session=held["session"], lease=held), timeout)
        except desktop.HarnessError as exc:
            if not isinstance(exc.__cause__, OSError) and "not attached" not in str(exc) and "closed the connection" not in str(exc):
                raise
            # Keep the gateway's listener while the poll loop reattaches.
            if self._leases.get(run) is held:
                self._connected.clear()
                self._session = None
                self._end_held_poll()
            if not await self._wait_for_holder(run) or run not in self._leases:
                raise
            fresh = self._leases[run]
            return await asyncio.to_thread(desktop.call, self._address, method,
                                           dict(params, session=fresh["session"], lease=fresh), timeout)
