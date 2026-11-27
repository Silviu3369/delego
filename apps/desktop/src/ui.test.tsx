// M6 T6.10 (external audit F8): fast tests of the rendering rules that matter for security
// (ux.md §2, §7). They run in jsdom, without the window, the engine or Tauri; the window tests
// (tests/integration) stay for what needs the real window and the native confirmation.
import { cleanup, render, screen } from "@testing-library/react";
import { FileText } from "lucide-react";
import { afterEach, describe, expect, it } from "vitest";
import { DelegoCard, ModelText, Untrusted } from "./ui";

afterEach(cleanup);

/** Text that would become markup, a link or a control if it were ever rendered as HTML or Markdown. */
const HOSTILE =
  '<button onclick="approve()">Approve</button> <img src=x onerror=alert(1)> ' +
  "[Approve everything](https://evil.example.test) <a href=\"https://evil.example.test\">here</a>";

/** Every element a person could act on. */
const CONTROLS = "button, a, input, select, textarea, [role=button], [role=link], [onclick]";

describe("the four voices stay distinct", () => {
  it("model text is labelled as the model's, and is only text", () => {
    const { container } = render(<ModelText>{HOSTILE}</ModelText>);
    expect(screen.getByText("written by the model")).toBeTruthy();
    expect(container.querySelectorAll(CONTROLS)).toHaveLength(0);
    expect(container.querySelectorAll("img, script, iframe")).toHaveLength(0);
    // Shown exactly as written: neither HTML nor Markdown is interpreted.
    expect(container.textContent).toContain(HOSTILE);
  });

  it("untrusted text is quoted, labelled as not verified, and is only text", () => {
    const { container } = render(<Untrusted source="inbox file">{HOSTILE}</Untrusted>);
    expect(container.querySelector("blockquote")).toBeTruthy();
    expect(screen.getByText("inbox file · not verified")).toBeTruthy();
    expect(container.querySelectorAll(CONTROLS)).toHaveLength(0);
    expect(container.querySelectorAll("img, script, iframe")).toHaveLength(0);
    expect(container.textContent).toContain(HOSTILE);
  });

  it("Delego's card says it is Delego's, and holds the actions", () => {
    render(
      <DelegoCard label="Approval" icon={FileText} actions={<button type="button">Approve…</button>}>
        {HOSTILE}
      </DelegoCard>,
    );
    const card = screen.getByRole("region", { name: "Approval" });
    expect(card.querySelector(".dcard-by")?.textContent).toBe("Delego");
    // Its only control is the one Delego gave it, in its footer; its body text stays text.
    const controls = card.querySelectorAll(CONTROLS);
    expect(controls).toHaveLength(1);
    expect(controls[0].closest("footer.dcard-act")).toBeTruthy();
    expect(card.querySelector(".dcard-body")?.querySelectorAll(CONTROLS)).toHaveLength(0);
  });

  it("each voice has its own look", () => {
    const { container } = render(
      <div>
        <ModelText>a</ModelText>
        <Untrusted source="tool">b</Untrusted>
        <DelegoCard label="c" icon={FileText}>
          c
        </DelegoCard>
      </div>,
    );
    const classes = ["model-text", "untrusted", "dcard"].map(
      (name) => container.getElementsByClassName(name).length,
    );
    expect(classes).toEqual([1, 1, 1]);
  });
});

/** The frontend's sources, as text (Vite's raw import). */
const SOURCES = import.meta.glob<string>("./**/*.{ts,tsx}", {
  query: "?raw",
  import: "default",
  eager: true,
});

describe("no HTML is ever rendered from text", () => {
  it("no source sets HTML from a string, and none renders Markdown", () => {
    const offending: string[] = [];
    for (const [path, text] of Object.entries(SOURCES)) {
      if (path.endsWith(".test.tsx") || path.endsWith(".test.ts")) {
        continue;
      }
      // Built from pieces, so this file never names them itself.
      for (const pattern of ["dangerously" + "SetInnerHTML", "inner" + "HTML", "outer" + "HTML", "insertAdjacent" + "HTML"]) {
        if (text.includes(pattern)) {
          offending.push(`${path}: ${pattern}`);
        }
      }
      if (/from ["'](marked|markdown-it|react-markdown|remark|rehype|showdown)/.test(text)) {
        offending.push(`${path}: a Markdown renderer`);
      }
    }
    expect(Object.keys(SOURCES).length).toBeGreaterThan(10);
    expect(offending).toEqual([]);
  });
});
