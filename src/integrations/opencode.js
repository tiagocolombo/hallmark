// Hallmark's hooks for OpenCode. Written by `hall setup opencode`, which
// replaces this file. Each hook calls `hall hook <event>`; when hall can't
// answer, nothing is blocked.
import { spawn } from "node:child_process";

const HALL = "__HALL__";
const SHELL = new Set(["bash", "shell"]);
const EDIT = new Set(["edit", "write", "multiedit", "patch", "apply_patch"]);

function hall(event, input) {
  return new Promise((resolve) => {
    let out = "";
    const done = () => {
      try {
        resolve(JSON.parse(out));
      } catch {
        resolve({});
      }
    };
    try {
      const p = spawn(HALL, ["hook", event, "--engine", "opencode"], {
        stdio: ["pipe", "pipe", "ignore"],
        timeout: 10000,
        windowsHide: true,
      });
      p.on("error", () => resolve({}));
      p.stdin.on("error", () => {});
      p.stdout.on("data", (d) => (out += d));
      p.on("close", done);
      p.stdin.end(JSON.stringify(input));
    } catch {
      resolve({});
    }
  });
}

export const Hallmark = async ({ directory }) => {
  if (process.env.HALL_NO_HOOKS) return {};
  const start = new Map(); // session → what hall said when it began
  const note = new Map(); // session → what hall said about the last prompt
  const said = new Map(); // session → the last answer
  const send = (event, session_id, more) =>
    hall(event, { session_id, cwd: directory, ...more });
  return {
    "chat.message": async ({ sessionID }, { parts }) => {
      if (!start.has(sessionID)) {
        start.set(sessionID, (await send("session-start", sessionID, { source: "startup" })).context);
      }
      const prompt = (parts || [])
        .filter((p) => p.type === "text" && !p.synthetic)
        .map((p) => p.text)
        .join("\n");
      note.set(sessionID, (await send("user-prompt-submit", sessionID, { prompt })).context);
    },
    "experimental.chat.system.transform": async ({ sessionID }, { system }) => {
      for (const text of [start.get(sessionID), note.get(sessionID)]) if (text) system.push(text);
    },
    "tool.execute.before": async ({ tool, sessionID }, { args }) => {
      if (!SHELL.has(tool) && !EDIT.has(tool)) return;
      const r = await send("pre-tool-use", sessionID, { tool_name: tool, tool_input: args });
      if (r.decision === "deny") throw new Error(r.reason);
    },
    "tool.execute.after": async ({ tool, sessionID, args }, { output }) => {
      if (!SHELL.has(tool)) return;
      await send("post-tool-use", sessionID, { tool_name: tool, tool_input: args, tool_response: { output } });
    },
    "experimental.text.complete": async ({ sessionID }, { text }) => {
      said.set(sessionID, text);
    },
    event: async ({ event }) => {
      const id = event.properties?.sessionID;
      if (!id) return;
      if (event.type === "session.idle") {
        await send("stop", id, { last_assistant_message: said.get(id) });
        said.delete(id);
      } else if (event.type === "permission.asked") {
        await send("notification", id, { message: "OpenCode needs you", notification_type: "permission_prompt" });
      } else if (event.type === "session.deleted") {
        for (const m of [start, note, said]) m.delete(id);
      }
    },
  };
};
