import { FileText, Hash, Mail, MessageCircle, SquareTerminal, Users, type LucideIcon } from "lucide-react";

export interface AppFile {
  id: string;
  label: string;
  icon: LucideIcon;
  art: string;
  kind: string;
  title: string;
  line: string;
  screen: string;
  island: { app: string; time: string; body: string; mono?: boolean; action: string };
}

export const APPS: AppFile[] = [
  {
    id: "terminal",
    label: "Terminal",
    icon: SquareTerminal,
    art: "linear-gradient(160deg,#3a3d46,#0d0e11)",
    kind: "Fix",
    title: "Terminal",
    line: "Reads the error and writes the command.",
    screen: "linear-gradient(160deg,#1b2a4a,#0c1220)",
    island: { app: "Windows Terminal", time: "1.1s", body: "cargo add serde --features derive", mono: true, action: "Paste & run" },
  },
  {
    id: "whatsapp",
    label: "WhatsApp",
    icon: MessageCircle,
    art: "linear-gradient(160deg,#3ddc84,#128c4a)",
    kind: "Reply",
    title: "WhatsApp",
    line: "Drafts the reply. You press send.",
    screen: "linear-gradient(160deg,#1f3a2c,#0b1510)",
    island: { app: "WhatsApp · Priya", time: "1.3s", body: "Sounds good! I'll be there by 7.", action: "Paste reply" },
  },
  {
    id: "pdf",
    label: "PDF",
    icon: FileText,
    art: "linear-gradient(160deg,#ff5a4e,#b3140c)",
    kind: "Extract",
    title: "PDF tables",
    line: "Tables to Excel from the layout. No model, no made-up numbers.",
    screen: "linear-gradient(160deg,#4a2e17,#170e07)",
    island: { app: "Acrobat · table found", time: "0.4s", body: "4 × 3 table → table.xlsx", mono: true, action: "Save to Excel" },
  },
  {
    id: "gmail",
    label: "Gmail",
    icon: Mail,
    art: "linear-gradient(160deg,#f4f4f6,#c9cad0)",
    kind: "Reply",
    title: "Gmail",
    line: "Answers the thread in your tone.",
    screen: "linear-gradient(160deg,#3d1a1a,#150808)",
    island: { app: "Gmail · Re: invoice", time: "1.2s", body: "Thanks! Paid today, receipt attached.", action: "Paste reply" },
  },
  {
    id: "slack",
    label: "Slack",
    icon: Hash,
    art: "linear-gradient(160deg,#7b3fa0,#3b1450)",
    kind: "Summary",
    title: "Slack",
    line: "One line on what you missed.",
    screen: "linear-gradient(160deg,#3a2140,#140b17)",
    island: { app: "Slack · #launch", time: "1.0s", body: "Launch moved to Friday; QA needs your sign-off.", action: "Copy" },
  },
  {
    id: "teams",
    label: "Teams",
    icon: Users,
    art: "linear-gradient(160deg,#6b72e8,#343a9e)",
    kind: "Reply",
    title: "Teams",
    line: "Short, polite, ready to paste.",
    screen: "linear-gradient(160deg,#1b2350,#0a0d1f)",
    island: { app: "Teams · Arjun", time: "1.2s", body: "Yes, I can take the 3 pm review.", action: "Paste reply" },
  },
];

// Top-left of each icon relative to the hero centre, in APPS order. One is picked per visit.
export const LAYOUTS = {
  desktop: [
    [[-420, -230], [200, -290], [360, -90], [250, 190], [-310, -10], [-440, 170]],
    [[-300, 150], [-280, -260], [330, -20], [270, -280], [-460, -90], [280, 200]],
    [[-270, 200], [190, 150], [330, -280], [-450, -40], [310, -60], [-300, -290]],
  ],
  mobile: [
    [[-160, -330], [-30, -320], [100, -330], [-160, 210], [-30, 225], [100, 210]],
    [[-30, -335], [-160, 215], [100, 225], [-30, 230], [100, -320], [-160, -320]],
  ],
} as const;
