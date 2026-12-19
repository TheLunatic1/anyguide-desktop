// The words and facts on the page. They follow README.md and docs/MCP.md:
// change them together.

export const sections = [
  { id: "try", name: "Try it" },
  { id: "modes", name: "Modes" },
  { id: "features", name: "Features" },
  { id: "screens", name: "Screens" },
  { id: "ai", name: "Your AI" },
  { id: "agents", name: "AI agents" },
  { id: "safety", name: "Safety" },
  { id: "source", name: "Source" },
];

export const features = [
  {
    name: "Finds the button",
    tags: ["Buttons", "Menus", "Fields", "Lists"],
    text: "AnyGuide reads the buttons, menus, fields, tabs and lists in a window through Windows UI Automation, the same system that screen readers use. It sees which windows are open, and can open an app from your Start menu.",
  },
  {
    name: "Points and waits",
    tags: ["Glowing ring", "Short message"],
    text: "It puts a glow and one short sentence around a single thing, and notices when you click it. Then it looks at the window again and shows the next step.",
  },
  {
    name: "Speaks your language",
    tags: ["Your words", "Any Windows language"],
    text: "Say what you want in your own words, in any language your AI understands. AnyGuide reads apps in whatever language Windows uses.",
  },
  {
    name: "Reads text in pictures",
    tags: ["Apps with their own buttons"],
    text: "Some apps draw their own buttons, so Windows cannot list them. AnyGuide takes a picture of that one window and reads it with the text recognition built into Windows.",
  },
  {
    name: "Looks at the screen",
    tags: ["Drawings", "Icons", "Asks every time"],
    text: "If your AI can see pictures, it can ask to look at a window or the whole screen. That helps with drawings, icons without a name, and how something looks. You are asked every time, and pictures are never saved.",
  },
  {
    name: "Clicks, types and scrolls",
    tags: ["Only if you allow it"],
    text: "Click, right-click, double-click, type, press keys and scroll. About a second before each one, AnyGuide shows what it is going to do, so you can stop it.",
  },
  {
    name: "Helps with the rest of the PC",
    tags: ["Files", "Clipboard", "PowerShell"],
    text: "List and find files, read and write text files, move, copy and delete (to the Recycle Bin), open files and web pages, close apps, use the clipboard, and run a PowerShell command after showing it to you.",
  },
  {
    name: "Always one shortcut away",
    tags: ["Ctrl", "Shift", "F1"],
    text: "Ctrl+Shift+F1 opens and hides AnyGuide anywhere, and stops it while it works. When you close the window, it stays next to the clock.",
  },
];

export interface Screen {
  file: string;
  name: string;
  text: string;
  width: number;
  height: number;
  ground: string;
}

export const screens: Screen[] = [
  { file: "ring", name: "The ring", text: "“Save this letter as a PDF”, in Show me how. The ring points, and you click.", width: 1040, height: 640, ground: "#34435c" },
  { file: "mode", name: "Ask and choose", text: "Type what you want to do, then choose how much AnyGuide may do.", width: 660, height: 345, ground: "#ffb400" },
  { file: "connect", name: "Connect AI apps", text: "One click lets another AI app use AnyGuide over MCP.", width: 660, height: 882, ground: "#dcdcdc" },
  { file: "welcome", name: "Welcome", text: "The first screen says what AnyGuide does and what it can see.", width: 660, height: 475, ground: "#8a8f96" },
  { file: "settings", name: "Settings", text: "Choose an AI by name: on this PC, online and free to try, or paid.", width: 660, height: 931, ground: "#ffb400" },
  { file: "keys", name: "Keys", text: "Every key, how it is doing, and what is wrong if something is.", width: 660, height: 857, ground: "#dcdcdc" },
  { file: "backups", name: "Backup AIs", text: "Choose who takes over when your AI reaches a limit.", width: 660, height: 484, ground: "#34435c" },
];

export type Kind = "pc" | "free" | "paid";

export const kinds: Record<Kind, { name: string; text: string }> = {
  pc: {
    name: "On your PC",
    text: "With Ollama or LM Studio, a model runs on your own PC. You need no account, and what AnyGuide reads stays there. FreeLLMAPI also runs on your PC, but passes your text on to online services.",
  },
  free: {
    name: "Free to try online",
    text: "Get a key from the service and paste it in. Each service sets its own limits, and some may use what you send on a free account to train their AI.",
  },
  paid: {
    name: "Paid online",
    text: "Use the account you already have. The service bills you directly. AnyGuide itself costs nothing.",
  },
};

export const services: { name: string; kind: Kind }[] = [
  ...["Ollama", "LM Studio", "FreeLLMAPI"].map((name) => ({ name, kind: "pc" as const })),
  ...["Google Gemini", "Groq", "Cerebras", "Mistral", "OpenRouter", "NVIDIA", "Cohere", "Hugging Face", "Z.ai", "Ollama Cloud"].map(
    (name) => ({ name, kind: "free" as const }),
  ),
  ...["OpenAI", "Anthropic", "DeepSeek", "xAI", "Together", "Fireworks", "Moonshot", "Qwen", "SiliconFlow"].map((name) => ({
    name,
    kind: "paid" as const,
  })),
];

export const lookTools = [
  "list_windows", "open_app", "read_window", "wait_for", "show_step", "system_info",
  "list_processes", "list_folder", "find_files", "read_file", "read_clipboard", "screenshot",
];
export const actTools = [
  "press", "type_text", "press_keys", "right_click", "double_click", "scroll", "open_path", "write_file",
  "move_path", "copy_path", "delete_path", "write_clipboard", "close_app", "run_command", "click_at", "type_keys",
];

export const agentApps = [
  "Antigravity", "Claude Code", "Claude Desktop", "Codex", "Cursor", "Gemini CLI", "LM Studio", "VS Code", "Windsurf",
];

export const rules = [
  { name: "“Show me how” never clicks or types", text: "It can bring a window to the front, and open an app if you say yes. Every click is yours. AnyGuide always starts in this mode." },
  { name: "You see it first", text: "Before each click, key press, typing or scrolling, AnyGuide shows for about one second what it is going to do." },
  { name: "Stop means stop", text: "Press Stop, Esc or Ctrl+Shift+F1. After that, AnyGuide asks before its next action in that task, even in “Do it for me”." },
  { name: "You approve, not the AI", text: "The question is a normal Windows dialog with No already selected. AnyGuide never lets an AI see or press its own windows." },
  { name: "No passwords", text: "AnyGuide refuses to type into password fields. It never opens the folders where Windows keeps saved passwords." },
  { name: "Commands always ask", text: "Before a PowerShell command runs, you see the exact command, in every mode. AnyGuide never asks for administrator rights." },
];

export const questions = [
  { q: "Is it really free?", a: "Yes. AnyGuide is free and open source under the Apache 2.0 license, with no account and no tracking. It needs an AI to think with: that can be a free one on your own PC, or an online service, which may charge you." },
  { q: "What does the AI get to see?", a: "While AnyGuide works, it can read the windows you have open: titles, buttons, files, messages and sometimes all the text in a window. That goes to the AI you choose. With a model that runs on your PC, it stays there. Close private things before you start." },
  { q: "What is saved?", a: "Your settings, which controls each app has, and how your keys are doing. Keys themselves are in Windows Credential Manager, never in a file. Conversations and pictures are not saved." },
  { q: "What happens when my AI reaches its limit?", a: "You can add several keys for one service, and AnyGuide goes on with the next. You can also choose backup AIs that take over and continue the task. There are none until you add one." },
  { q: "Does it work on a Mac or a phone?", a: "Not today. AnyGuide is for Windows, and is made on Windows 11. An Android version is planned, but does not exist yet." },
  { q: "What can it not do yet?", a: "It cannot answer administrator prompts, because Windows hides them from other apps. It cannot find icons without text unless your AI can see pictures. Windows text recognition does not know every language, for example Bangla. The AnyGuide window does not work with screen readers yet." },
];
