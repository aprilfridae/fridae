#!/usr/bin/env python
"""fridae-cli: the Python tools behind Fridae.

    fridae-cli.exe --mcp       MCP server (what agents connect to)
    fridae-cli.exe --rbx ...   command line (fridae-cli.exe --rbx doctor)

The window itself is the Rust program in app-rs (Fridae.exe).
"""
import os, sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))


def main():
    # before anything goes online: this build's own OpenSSL may know no trusted certificates on this computer
    import rbxpaths
    rbxpaths.trust_certificates()
    if "--mcp" in sys.argv[1:2]:
        import rbxkit_mcp
        rbxkit_mcp.main()
    elif "--rbx" in sys.argv[1:2]:
        import rbx
        rbx.main(sys.argv[2:])
    elif "--exec" in sys.argv[1:2]:
        import json, socket
        port = int(os.environ["FRIDAE_EXEC_PORT"])
        token = os.environ["FRIDAE_EXEC_TOKEN"]
        class ToolError(RuntimeError):
            def __init__(self, code, message):
                self.code = code
                self.message = message
                super().__init__(f"{code}: {message}")
        def _rpc(payload):
            payload["token"] = token
            raw = (json.dumps(payload, separators=(",", ":")) + "\n").encode("utf-8")
            with socket.create_connection(("127.0.0.1", port), timeout=120) as sock:
                sock.sendall(raw)
                sock.shutdown(socket.SHUT_WR)
                chunks = []
                while True:
                    buf = sock.recv(65536)
                    if not buf:
                        break
                    chunks.append(buf)
            line = b"".join(chunks).decode("utf-8", errors="replace").strip()
            if not line:
                raise ToolError("orchestration_error", "Empty RPC response from Fridae.")
            return json.loads(line)
        def tools():
            resp = _rpc({"op": "list"})
            if not resp.get("ok"):
                raise ToolError(resp.get("code", "orchestration_error"), resp.get("error", "Failed to list tools."))
            return resp.get("tools", [])
        def call(name, arguments=None, **kwargs):
            if arguments is None:
                args = dict(kwargs)
            elif isinstance(arguments, dict):
                args = dict(arguments)
                args.update(kwargs)
            else:
                raise TypeError("arguments must be a dict or None")
            resp = _rpc({"op": "call", "name": str(name), "arguments": args})
            if not resp.get("ok"):
                raise ToolError(resp.get("code", "orchestration_error"), resp.get("error", "Tool call failed."))
            return resp.get("result")
        def try_call(name, arguments=None, **kwargs):
            try:
                return call(name, arguments, **kwargs), None
            except ToolError as exc:
                return None, {"code": exc.code, "message": exc.message}
        class _FridaeProxy:
            def __getattr__(self, name):
                if name.startswith("_"):
                    raise AttributeError(name)
                def _invoke(arguments=None, **kwargs):
                    return call(name, arguments, **kwargs)
                _invoke.__name__ = name
                return _invoke
        ns = {"__name__": "__main__", "call": call, "try_call": try_call, "tools": tools, "fridae": _FridaeProxy(), "ToolError": ToolError}
        exec(compile(sys.stdin.read(), "<execute_code>", "exec"), ns, ns)
    else:
        sys.exit(__doc__)


if __name__ == "__main__":
    main()
