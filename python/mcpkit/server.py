"""A small MCP server for Python tools: JSON-RPC 2.0 with initialize, ping, tools/list and tools/call, standard
library only. The Go server package's contract. serve() runs it over stdio (newline-delimited JSON); respond()
answers one message, for other transports.
"""
from dataclasses import dataclass
import json
import sys
from typing import Any, Callable

VERSIONS = ("2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05")    # newest first: offered for unknown ones
PARSE_ERROR, INVALID_REQUEST, METHOD_NOT_FOUND, INVALID_PARAMS = -32700, -32600, -32601, -32602


class InvalidArguments(ValueError):
    """Raised by a tool call for arguments it cannot take: answered as JSON-RPC invalid params."""


def text(value, error=False):
    """A tool result with one text item; error marks a failure the agent should read and act on."""
    result = {"content": [{"type": "text", "text": value}]}
    if error:
        result["isError"] = True
    return result


@dataclass
class Tool:
    """One MCP tool. call(arguments) returns a result (see text()); it raises InvalidArguments for arguments it
    cannot take, and any other exception becomes an error result, so one bad call never ends the session."""
    name: str
    description: str
    input_schema: dict
    call: Callable[[dict], dict]
    annotations: Any = None


@dataclass
class Server:
    name: str
    version: str
    instructions: str = ""      # the agent guide's first paragraph
    tools: tuple = ()
    error_text: Callable[[Exception], str] = lambda e: f"{type(e).__name__}: {e}"   # how a failed call reads

    def listing(self):
        tools = []
        for t in self.tools:
            item = {"name": t.name, "description": t.description, "inputSchema": t.input_schema}
            if t.annotations is not None:
                item["annotations"] = t.annotations
            tools.append(item)
        return tools

    def respond(self, message):
        """The answer to one decoded message, or None for a notification or a client's response."""
        if not isinstance(message, dict):
            return error(None, INVALID_REQUEST, "JSON-RPC batches are not supported" if isinstance(message, list)
                         else "invalid JSON-RPC request")
        if "method" not in message and ("result" in message or "error" in message):
            return None
        if "id" not in message and isinstance(message.get("method"), str):
            return None
        rid = message.get("id")
        if message.get("jsonrpc") != "2.0" or not isinstance(message.get("method"), str) or not message["method"]:
            return error(rid, INVALID_REQUEST, "invalid JSON-RPC request")
        method, params = message["method"], message.get("params") or {}
        if method == "initialize":
            asked = params.get("protocolVersion") if isinstance(params, dict) else None
            result = {"protocolVersion": asked if asked in VERSIONS else VERSIONS[0],
                      "capabilities": {"tools": {}}, "serverInfo": {"name": self.name, "version": self.version}}
            if self.instructions:
                result["instructions"] = self.instructions
            return {"jsonrpc": "2.0", "id": rid, "result": result}
        if method == "ping":
            return {"jsonrpc": "2.0", "id": rid, "result": {}}
        if method == "tools/list":
            return {"jsonrpc": "2.0", "id": rid, "result": {"tools": self.listing()}}
        if method == "tools/call":
            if not isinstance(params, dict):
                return error(rid, INVALID_PARAMS, "invalid tools/call params")
            name, arguments = params.get("name"), params.get("arguments") or {}
            tool = next((t for t in self.tools if t.name == name), None)
            if tool is None or not isinstance(arguments, dict):
                return error(rid, INVALID_PARAMS, f"unknown tool {json.dumps(name)}" if tool is None
                             else "arguments must be an object")
            try:
                result = tool.call(arguments)
            except InvalidArguments as exc:
                return error(rid, INVALID_PARAMS, f"invalid arguments for {name}: {exc}")
            except Exception as exc:        # one bad call must not end the session
                result = text(self.error_text(exc), error=True)
            return {"jsonrpc": "2.0", "id": rid, "result": result}
        return error(rid, METHOD_NOT_FOUND, f"method not found: {method}")

    def serve(self, stdin=None, stdout=None):
        """Answer newline-delimited JSON-RPC from stdin on stdout until stdin ends. Returns 0."""
        stdin, stdout = stdin or sys.stdin.buffer, stdout or sys.stdout.buffer
        for line in stdin:
            if not line.strip():
                continue
            try:
                answer = self.respond(json.loads(line))
            except ValueError:
                answer = error(None, PARSE_ERROR, "parse error")
            if answer is not None:
                stdout.write(json.dumps(answer, ensure_ascii=False).encode() + b"\n")
                stdout.flush()
        return 0


def error(rid, code, message):
    return {"jsonrpc": "2.0", "id": rid, "error": {"code": code, "message": message}}
