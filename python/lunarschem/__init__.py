# SPDX-License-Identifier: GPL-3.0-or-later
"""Pure-Python automation, parametric generation, and waveform SDK for LunarSchem."""

from __future__ import annotations

from pathlib import Path
from typing import Optional, Sequence, Union

from .session import BatchBuilder, Client, Session, Waveform
from .transport import (
    ControlChannelTransport,
    LunarSchemError,
    HeadlessRpcTransport,
    default_session_file,
    find_cli_binary,
)

__version__ = "0.1.0"

__all__ = [
    "BatchBuilder",
    "Client",
    "ControlChannelTransport",
    "LunarSchemError",
    "HeadlessRpcTransport",
    "Session",
    "Waveform",
    "__version__",
    "connect",
    "default_session_file",
    "find_cli_binary",
    "headless",
]


def connect(
    session_file: Optional[Union[str, Path]] = None,
    *,
    addr: Optional[str] = None,
    token: Optional[str] = None,
    timeout: float = 15.0,
) -> Session:
    """Connect to a live `lunarschem-desktop` session over the loopback control channel."""
    if addr is not None or token is not None:
        if not addr or not token:
            raise LunarSchemError("both `addr` and `token` must be supplied together")
        transport = ControlChannelTransport(addr=addr, token=token, timeout=timeout)
    else:
        transport = ControlChannelTransport.from_discovery_file(
            session_file=session_file,
            timeout=timeout,
        )
    return Session(transport)


def headless(
    open_file: Optional[Union[str, Path]] = None,
    *,
    name: Optional[str] = None,
    lib_dirs: Sequence[Union[str, Path]] = (),
    descend: Sequence[str] = (),
    rcfile: Optional[Union[str, Path]] = None,
    project: Optional[Union[str, Path]] = None,
    no_rcfile: bool = False,
    cli_bin: Optional[str] = None,
) -> Session:
    """Launch a stateful headless `lunarschem-cli rpc` session over stdio pipes."""
    transport = HeadlessRpcTransport(
        open_file=open_file,
        name=name,
        lib_dirs=lib_dirs,
        descend=descend,
        rcfile=rcfile,
        project=project,
        no_rcfile=no_rcfile,
        cli_bin=cli_bin,
    )
    return Session(transport)
