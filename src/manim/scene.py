# ShortPilot — cảnh kiểu 3Blue1Brown dựng bằng Manim Community (MIT): đồ thị tự vẽ, hình biến hình.
# App ghi spec.json (kind, dur, text, items, curve, font) cạnh file này rồi gọi `manim render`.
from manim import *
import json

S = json.load(open("spec.json", encoding="utf-8"))
config.background_color = "#0d0d10"
config.frame_width = 9
config.frame_height = 16
FONT = S.get("font") or "Arial"
ITEMS = [str(x) for x in S.get("items", []) if str(x).strip()]


def clean(t):
    return " ".join(str(t).replace("|", " ").replace("*", "").split())


class Main(Scene):
    def construct(self):
        T = float(S["dur"])
        title = Text(clean(S.get("text", "")), font=FONT, weight=BOLD, font_size=78, color=WHITE).to_edge(UP, buff=2.6)
        if title.width > config.frame_width - 0.8:
            title.scale_to_fit_width(config.frame_width - 0.8)
        self.play(Write(title), run_time=min(0.8, T * 0.15))
        if S["kind"] == "graph":
            self.graph(T)
        else:
            self.morph(T)
        rest = T - self.renderer.time
        if rest > 0.02:
            self.wait(rest)

    def graph(self, T):
        ax = Axes(x_range=[0, 10, 2], y_range=[0, 10, 2], x_length=7.2, y_length=8.2, tips=True,
                  axis_config={"color": GREY_B, "stroke_width": 4}).shift(DOWN * 1.0)
        labels = []
        if len(ITEMS) > 0:
            labels.append(Text(ITEMS[0], font=FONT, font_size=40).next_to(ax.x_axis, DOWN, buff=0.35).align_to(ax.x_axis, RIGHT))
        if len(ITEMS) > 1:
            labels.append(Text(ITEMS[1], font=FONT, font_size=40).next_to(ax.y_axis, UP, buff=0.2).align_to(ax.y_axis, LEFT))
        self.play(Create(ax), *[FadeIn(l) for l in labels], run_time=min(1.0, T * 0.2))
        fns = {
            "exp": lambda x: 0.6 * np.exp(x * 0.28),
            "log": lambda x: 3.2 * np.log(1 + x * 1.6),
            "down": lambda x: 9.2 - 0.82 * x,
            "wave": lambda x: 5 + 3 * np.sin(x * 1.2),
            "peak": lambda x: 1 + 8 * np.exp(-((x - 5.2) ** 2) / 3.5),
        }
        g = ax.plot(fns.get(S.get("curve", "up"), lambda x: 0.9 * x + 0.5), x_range=[0, 9.6], color=BLUE_C, stroke_width=8)
        dot = Dot(color=YELLOW, radius=0.14)
        dot.add_updater(lambda d: d.move_to(g.get_end()))
        self.add(dot)
        self.play(Create(g), run_time=max(1.2, T * 0.45), rate_func=smooth)
        if len(ITEMS) > 2:
            f = Text(ITEMS[2], font=FONT, font_size=56, color=YELLOW).move_to(ax.c2p(3.2, 8.2))
            self.play(FadeIn(f, shift=UP * 0.2), run_time=0.5)

    def morph(self, T):
        labels = ITEMS[:4] or ["A", "B"]
        shapes = [Square(side_length=4.6), Circle(radius=2.7), Triangle().scale(3.1), RegularPolygon(6).scale(2.7)]
        colors = [BLUE_C, RED_C, GREEN_C, YELLOW_C]
        step = max(0.9, (T - 1.2) / len(labels))
        cur = shapes[0].set_stroke(colors[0], 10).set_fill(colors[0], 0.18).shift(DOWN * 0.6)
        lab = Text(labels[0], font=FONT, font_size=72).next_to(cur, DOWN, buff=1.0)
        self.play(Create(cur), FadeIn(lab), run_time=min(1.0, step * 0.6))
        self.wait(step * 0.3)
        for k in range(1, len(labels)):
            nxt = shapes[k % 4].copy().set_stroke(colors[k % 4], 10).set_fill(colors[k % 4], 0.18).move_to(cur)
            nl = Text(labels[k], font=FONT, font_size=72).next_to(nxt, DOWN, buff=1.0)
            self.play(Transform(cur, nxt), Transform(lab, nl), run_time=min(1.0, step * 0.6))
            self.wait(step * 0.35)
