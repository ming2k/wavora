"""Wavora Glyphs generator: the source of truth for `assets/icons/`.

    python3 tools/icons/generate.py            # rewrites assets/icons/
    python3 tools/icons/generate.py <out-dir>  # writes elsewhere for review

Writes the SVG icon set into <out>/{outline,solid}/<name>.svg. Edit the glyph
definitions here, regenerate, and commit both; `assets/icons/README.md` holds
the drawing rules and `crates/wavora-ui/src/ui/icons.rs` the registry.

Grid: 24x24 box, 20x20 live area (2-unit padding), 2-unit round strokes.
Outline glyphs are stroke-only. Solid glyphs are pure-fill geometry sized to
match the outline extents directly (no fill+stroke doubling); counters are
reverse-wound (CCW) sub-paths cut out cleanly under the non-zero fill rule.
Open stems/lines in mixed glyphs (`music`, `playlist`) carry an explicit stroke.
"""

import math
import os
import sys

OUT = sys.argv[1] if len(sys.argv) > 1 else os.path.join(
    os.path.dirname(os.path.abspath(__file__)), "..", "..", "assets", "icons"
)

HEAD_OUTLINE = (
    '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" '
    'stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">'
)
HEAD_SOLID = '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="currentColor">'


def f(v):
    s = f"{v:.2f}".rstrip("0").rstrip(".")
    return "0" if s in ("-0", "") else s


def circle(cx, cy, r, cw=True):
    """Closed circle sub-path. cw=True is clockwise on screen (y down)."""
    s = 1 if cw else 0
    return (
        f"M{f(cx)} {f(cy - r)}A{f(r)} {f(r)} 0 1 {s} {f(cx)} {f(cy + r)}"
        f"A{f(r)} {f(r)} 0 1 {s} {f(cx)} {f(cy - r)}Z"
    )


def rrect(x, y, w, h, r, cw=True):
    """Closed rounded-rect sub-path with explicit winding."""
    if cw:
        return (
            f"M{f(x + r)} {f(y)}H{f(x + w - r)}A{f(r)} {f(r)} 0 0 1 {f(x + w)} {f(y + r)}"
            f"V{f(y + h - r)}A{f(r)} {f(r)} 0 0 1 {f(x + w - r)} {f(y + h)}"
            f"H{f(x + r)}A{f(r)} {f(r)} 0 0 1 {f(x)} {f(y + h - r)}"
            f"V{f(y + r)}A{f(r)} {f(r)} 0 0 1 {f(x + r)} {f(y)}Z"
        )
    return (
        f"M{f(x + r)} {f(y)}A{f(r)} {f(r)} 0 0 0 {f(x)} {f(y + r)}"
        f"V{f(y + h - r)}A{f(r)} {f(r)} 0 0 0 {f(x + r)} {f(y + h)}"
        f"H{f(x + w - r)}A{f(r)} {f(r)} 0 0 0 {f(x + w)} {f(y + h - r)}"
        f"V{f(y + r)}A{f(r)} {f(r)} 0 0 0 {f(x + w - r)} {f(y)}Z"
    )


def clock_hands_cutout():
    """Single non-overlapping CCW closed sub-path for the solid clock's hands.

    Built as one simple contour (vertical hand from (12, 6.8) to (12, 12), angled
    hand to (15.6, 14.4), half-width 1.05) with round caps and a round outer
    elbow matching the outline glyph's round join. No self-intersections, so both
    non-zero and even-odd fill rules punch a crisp cutout without stroke fill-in.
    """
    cx, cy = 12.0, 12.0
    h = 1.05
    # Vertical hand goes straight up to (12, 6.8); angled hand goes along (dx, dy).
    top_y = 6.8
    ex, ey = 15.6, 14.4
    dx, dy = ex - cx, ey - cy
    ln = math.hypot(dx, dy)
    ux, uy = dx / ln, dy / ln
    # Unit normal pointing up-right from the angled hand (in y-down coords).
    nx, ny = uy, -ux

    # Inner miter where right edge of vertical hand (x = cx + h) meets upper edge
    # of angled hand (passing through (cx + nx*h, cy + ny*h) along (ux, uy)).
    t_inner = ((cx + h) - (cx + nx * h)) / ux
    ix, iy = cx + h, (cy + ny * h) + t_inner * uy

    # Round outer elbow around (cx, cy): tangent on vertical left edge is
    # (cx - h, cy) and tangent on angled bottom edge is (cx - nx*h, cy - ny*h).
    c_bot = (cx - nx * h, cy - ny * h)

    # Endpoints of the angled hand cap.
    e_bot = (ex - nx * h, ey - ny * h)
    e_top = (ex + nx * h, ey + ny * h)

    # Traverse CCW (y-down): top-left -> down to elbow tangent -> CCW round join
    # arc around (cx, cy) -> bottom edge of angled hand -> CCW semicircular cap
    # around (ex, ey) -> upper edge to inner miter -> up right edge of vertical
    # hand -> CCW semicircular cap at top.
    r = f(h)
    return (
        f"M{f(cx - h)} {f(top_y)}"
        f"L{f(cx - h)} {f(cy)}"
        f"A{r} {r} 0 0 0 {f(c_bot[0])} {f(c_bot[1])}"
        f"L{f(e_bot[0])} {f(e_bot[1])}"
        f"A{r} {r} 0 0 0 {f(e_top[0])} {f(e_top[1])}"
        f"L{f(ix)} {f(iy)}"
        f"L{f(cx + h)} {f(top_y)}"
        f"A{r} {r} 0 0 0 {f(cx - h)} {f(top_y)}Z"
    )


def rounded_poly(pts, r):
    """Closed CW polygon with G1-tangent circular arc fillets of radius `r`."""
    n = len(pts)
    cmds = []
    for i in range(n):
        prev_pt = pts[(i - 1) % n]
        curr_pt = pts[i]
        next_pt = pts[(i + 1) % n]
        v1 = (prev_pt[0] - curr_pt[0], prev_pt[1] - curr_pt[1])
        v2 = (next_pt[0] - curr_pt[0], next_pt[1] - curr_pt[1])
        l1 = math.hypot(*v1)
        l2 = math.hypot(*v2)
        u1 = (v1[0] / l1, v1[1] / l1)
        u2 = (v2[0] / l2, v2[1] / l2)
        cos_t = max(-1.0, min(1.0, u1[0] * u2[0] + u1[1] * u2[1]))
        half_t = math.acos(cos_t) / 2.0
        dist = r / math.tan(half_t)
        max_d = min(l1, l2) * 0.45
        eff_r = r
        if dist > max_d:
            dist = max_d
            eff_r = dist * math.tan(half_t)
        p1 = (curr_pt[0] + u1[0] * dist, curr_pt[1] + u1[1] * dist)
        p2 = (curr_pt[0] + u2[0] * dist, curr_pt[1] + u2[1] * dist)
        cmds.append(("M" if i == 0 else "L") + f"{f(p1[0])} {f(p1[1])}")
        cmds.append(f"A{f(eff_r)} {f(eff_r)} 0 0 1 {f(p2[0])} {f(p2[1])}")
    return "".join(cmds) + "Z"


def gear(cx, cy, teeth, r_out, r_in, tip_deg, base_deg, corner=0.0):
    pts = []
    step = 360 / teeth
    for i in range(teeth):
        c = -90 + i * step
        for ang, r in (
            (c - base_deg, r_in),
            (c - tip_deg, r_out),
            (c + tip_deg, r_out),
            (c + base_deg, r_in),
        ):
            a = math.radians(ang)
            pts.append((cx + r * math.cos(a), cy + r * math.sin(a)))
    if corner <= 0.0:
        return "M" + "L".join(f"{f(x)} {f(y)}" for x, y in pts) + "Z"
    n = len(pts)
    cmds = []
    for i in range(n):
        prev_pt = pts[(i - 1) % n]
        curr_pt = pts[i]
        next_pt = pts[(i + 1) % n]
        v1 = (prev_pt[0] - curr_pt[0], prev_pt[1] - curr_pt[1])
        v2 = (next_pt[0] - curr_pt[0], next_pt[1] - curr_pt[1])
        l1 = math.hypot(*v1)
        l2 = math.hypot(*v2)
        d = min(corner, l1 * 0.45, l2 * 0.45)
        p1 = (curr_pt[0] + v1[0] / l1 * d, curr_pt[1] + v1[1] / l1 * d)
        p2 = (curr_pt[0] + v2[0] / l2 * d, curr_pt[1] + v2[1] / l2 * d)
        cmds.append(("M" if i == 0 else "L") + f"{f(p1[0])} {f(p1[1])}")
        cmds.append(f"Q{f(curr_pt[0])} {f(curr_pt[1])} {f(p2[0])} {f(p2[1])}")
    return "".join(cmds) + "Z"


# ---------------------------------------------------------------------------
# Shared geometry
# ---------------------------------------------------------------------------

HOME = (
    "M3.5 10.2a2 2 0 0 1 .74-1.55l6.5-5.3a2 2 0 0 1 2.52 0l6.5 5.3a2 2 0 0 1 .74 1.55V19"
    "a2 2 0 0 1-2 2h-3.5v-5a2.5 2.5 0 0 0-5 0v5H5.5a2 2 0 0 1-2-2z"
)
HOME_SOLID = (
    "M2.5 10.1a2.5 2.5 0 0 1 .92-1.94l7-5.6a2.5 2.5 0 0 1 3.16 0l7 5.6a2.5 2.5 0 0 1 .92 1.94V19.5"
    "a2.5 2.5 0 0 1-2.5 2.5H14v-5.5a2 2 0 0 0-4 0V22H5a2.5 2.5 0 0 1-2.5-2.5z"
)
HEART = (
    "M12 20.2C6.6 17 3 13.4 3 9.3 3 6.4 5.2 4 8 4c1.7 0 3.1.8 4 2.1C12.9 4.8 14.3 4 16 4"
    "c2.8 0 5 2.4 5 5.3 0 4.1-3.6 7.7-9 10.9z"
)
HEART_SOLID = (
    "M12 21.2C6.1 17.7 2 13.8 2 9.2 2 5.8 4.6 3 7.8 3c1.8 0 3.3.9 4.2 2.2C12.9 3.9 14.4 3 16.2 3"
    " 19.4 3 22 5.8 22 9.2c0 4.6-4.1 8.5-10 12z"
)
FOLDER = (
    "M3 6.5a2.5 2.5 0 0 1 2.5-2.5h3.3a2 2 0 0 1 1.5.67L11.8 6.5h6.7A2.5 2.5 0 0 1 21 9v8.5"
    "a2.5 2.5 0 0 1-2.5 2.5h-13A2.5 2.5 0 0 1 3 17.5z"
)
FOLDER_SOLID = (
    "M2 6a3 3 0 0 1 3-3h3.5a2.5 2.5 0 0 1 1.9.87L12 5.7h7a3 3 0 0 1 3 3V18"
    "a3 3 0 0 1-3 3H5a3 3 0 0 1-3-3z"
)
# A four-point spark (visual stage) plus a small companion spark.
SPARK = (
    "M10 3.5c.5 3.6 2.4 5.5 6 6-3.6.5-5.5 2.4-6 6-.5-3.6-2.4-5.5-6-6 3.6-.5 5.5-2.4 6-6z"
)
SPARK_SMALL = "M18 14.5c.25 1.8 1.2 2.75 3 3-1.8.25-2.75 1.2-3 3-.25-1.8-1.2-2.75-3-3 1.8-.25 2.75-1.2 3-3z"
SPARK_SOLID = (
    "M10 2.5c.6 4.2 2.8 6.4 7 7-4.2.6-6.4 2.8-7 7-.6-4.2-2.8-6.4-7-7 4.2-.6 6.4-2.8 7-7z"
)
SPARK_SMALL_SOLID = (
    "M18 13.5c.35 2.4 1.6 3.65 4 4-2.4.35-3.65 1.6-4 4-.35-2.4-1.6-3.65-4-4 2.4-.35 3.65-1.6 4-4z"
)
NOTE_STEMS = "M9 17.5V6.2a1 1 0 0 1 .8-1l9-1.9a1 1 0 0 1 1.2 1V15.5"
GEAR = gear(12, 12, 8, 9.2, 7.0, 9, 15)
GEAR_SOLID = gear(12, 12, 8, 10.1, 7.6, 10.5, 16, corner=0.7)

ICONS = {}


def outline(name, body):
    ICONS.setdefault(name, {})["outline"] = body


def solid(name, body):
    ICONS.setdefault(name, {})["solid"] = body


def p(d, **attrs):
    extra = "".join(f' {k.replace("_", "-")}="{v}"' for k, v in attrs.items())
    return f'<path d="{d}"{extra}/>'


def stroke_p(d):
    return p(
        d,
        fill="none",
        stroke="currentColor",
        stroke_width="2",
        stroke_linecap="round",
        stroke_linejoin="round",
    )


# ---------------------------------------------------------------------------
# Navigation destinations (outline + solid)
# ---------------------------------------------------------------------------

outline("home", p(HOME))
solid("home", p(HOME_SOLID))

# Songs: a beamed pair of notes.
outline("music", p(NOTE_STEMS) + p(circle(6.5, 17.5, 2.5)) + p(circle(17.5, 15.5, 2.5)))
solid(
    "music",
    stroke_p(NOTE_STEMS) + p(circle(6.5, 17.5, 3.5)) + p(circle(17.5, 15.5, 3.5)),
)

# Album: a disc with a spindle hole and a groove highlight.
outline("album", p(circle(12, 12, 9)) + p(circle(12, 12, 2.5)) + p("M16.6 8.6a5.5 5.5 0 0 0-2.4-2"))
solid("album", p(circle(12, 12, 10, cw=True) + circle(12, 12, 2.5, cw=False)))

outline("stage", p(SPARK) + p(SPARK_SMALL))
solid("stage", p(SPARK_SOLID) + p(SPARK_SMALL_SOLID))

outline("heart", p(HEART))
solid("heart", p(HEART_SOLID))

outline("clock", p(circle(12, 12, 9)) + p("M12 7.5V12l3 2"))
solid("clock", p(circle(12, 12, 10, cw=True) + clock_hands_cutout()))

outline("folder", p(FOLDER))
solid("folder", p(FOLDER_SOLID))

# Playlists: list lines with a trailing note.
PLAYLIST_LINES = "M3 5.5h12M3 10.5h12M3 15.5h6"
PLAYLIST_STEM = "M18.5 17.5V8.5l2.5 1.2"
outline("playlist", p(PLAYLIST_LINES) + p(circle(16, 17.5, 2.5)) + p(PLAYLIST_STEM))
solid(
    "playlist",
    stroke_p(PLAYLIST_LINES) + p(circle(16, 17.5, 3.5)) + stroke_p(PLAYLIST_STEM),
)

outline("settings", p(GEAR) + p(circle(12, 12, 3)))
solid("settings", p(GEAR_SOLID + circle(12, 12, 3.0, cw=False)))

# ---------------------------------------------------------------------------
# Player
# ---------------------------------------------------------------------------

PLAY = rounded_poly([(6.5, 3.6), (20.5, 12.0), (6.5, 20.4)], 1.6)
solid("play", p(PLAY))
solid("pause", p(rrect(5, 3.5, 5.5, 17, 2)) + p(rrect(13.5, 3.5, 5.5, 17, 2)))
NEXT_TRI = rounded_poly([(4.0, 4.2), (16.2, 12.0), (4.0, 19.8)], 1.4)
solid("skip-forward", p(NEXT_TRI) + p(rrect(16.5, 4.5, 3.5, 15, 1.75)))
PREV_TRI = rounded_poly([(20.0, 4.2), (20.0, 19.8), (7.8, 12.0)], 1.4)
solid("skip-back", p(PREV_TRI) + p(rrect(4.0, 4.5, 3.5, 15, 1.75)))

outline(
    "shuffle",
    p("M3 17h2.2a4 4 0 0 0 3.3-1.75l5-7.5A4 4 0 0 1 16.8 6H21")
    + p("M3 7h2.2a4 4 0 0 1 3.3 1.75l.7 1.05")
    + p("M14.8 14.2l.7 1.05A4 4 0 0 0 18.8 17H21")
    + p("M18 3l3 3-3 3")
    + p("M18 14l3 3-3 3"),
)
REPEAT = (
    p("M17 2.5l3 3-3 3")
    + p("M4 11.5V10a4.5 4.5 0 0 1 4.5-4.5H20")
    + p("M7 21.5l-3-3 3-3")
    + p("M20 12.5V14a4.5 4.5 0 0 1-4.5 4.5H4")
)
outline("repeat", REPEAT)
outline("repeat-one", REPEAT + p("M10.8 10.3 12.3 9.5v5.2"))

# Round both the throat and the lip of the cone in the geometry itself.
SPEAKER = (
    "M3 10a1.5 1.5 0 0 1 1.5-1.5H6q.7 0 1.25-.45L10 5.8"
    "Q11.5 4.6 11.5 6.5v11q0 1.9-1.5.7l-2.75-2.25Q6.7 15.5 6 15.5"
    "H4.5A1.5 1.5 0 0 1 3 14z"
)
outline("volume-high", p(SPEAKER) + p("M15 9.2a4 4 0 0 1 0 5.6") + p("M18 6.3a8 8 0 0 1 0 11.4"))
outline("volume-low", p(SPEAKER) + p("M15 9.2a4 4 0 0 1 0 5.6"))
outline("volume-mute", p(SPEAKER) + p("M15.5 9.5l5 5M20.5 9.5l-5 5"))

# Lyrics: a rounded speech bubble containing a solid pair of quotation marks
# (unmistakably lyrics at 18px, never misread as "99").
LYRICS_BUBBLE = (
    "M6 17.5H5.5a2.5 2.5 0 0 1-2.5-2.5V6a2.5 2.5 0 0 1 2.5-2.5h13"
    "A2.5 2.5 0 0 1 21 6v9a2.5 2.5 0 0 1-2.5 2.5H10.5L6 20.5z"
)
LYRICS_QUOTE_L = (
    "M11.3 9.5a1.4 1.4 0 1 0-2.8 0 1.4 1.4 0 0 0 1.6 1.38"
    "c-.12.7-.52 1.25-1.15 1.62a.45.45 0 0 0 .42.8c1.25-.55 1.93-1.72 1.93-3.8z"
)
LYRICS_QUOTE_R = (
    "M15.5 9.5a1.4 1.4 0 1 0-2.8 0 1.4 1.4 0 0 0 1.6 1.38"
    "c-.12.7-.52 1.25-1.15 1.62a.45.45 0 0 0 .42.8c1.25-.55 1.93-1.72 1.93-3.8z"
)
outline(
    "lyrics",
    p(LYRICS_BUBBLE)
    + p(LYRICS_QUOTE_L, fill="currentColor", stroke="none")
    + p(LYRICS_QUOTE_R, fill="currentColor", stroke="none"),
)
QUEUE_LINES = "M3 5.5h14M3 10.5h14M3 15.5h7"
outline("queue", p(QUEUE_LINES) + p("M14 13.8v5.4a.6.6 0 0 0 .9.5l4.3-2.7a.6.6 0 0 0 0-1l-4.3-2.7a.6.6 0 0 0-.9.5z"))
# Playback speed: a gauge with a needle.
outline("speed", p("M4.2 17.5A9 9 0 1 1 19.8 17.5") + p("M12 13.5l3.5-4.5") + p(circle(12, 13.5, 0.4)))
# Audio fidelity / codec badge glyph: a waveform.
outline("waveform", p("M3 12h1.5M7 8.5v7M10.5 5v14M14 8v8M17.5 10v4M21 12h-.01"))

# ---------------------------------------------------------------------------
# Actions
# ---------------------------------------------------------------------------

outline("search", p(circle(10.5, 10.5, 6.5)) + p("M15.5 15.5 20.5 20.5"))
outline("plus", p("M12 5v14M5 12h14"))
outline("x", p("M6.5 6.5l11 11M17.5 6.5l-11 11"))
outline("check", p("M5 12.5 9.5 17 19 7.5"))
outline("chevron-left", p("M14.5 6 8.5 12l6 6"))
outline("chevron-right", p("M9.5 6l6 6-6 6"))
outline("chevron-down", p("M6 9.5l6 6 6-6"))
outline("chevron-up", p("M6 14.5l6-6 6 6"))
outline("more", p("M5.5 12h.01M12 12h.01M18.5 12h.01", stroke_width="3"))
outline(
    "trash",
    p("M4 6.5h16")
    + p("M9 6.5V5a1.5 1.5 0 0 1 1.5-1.5h3A1.5 1.5 0 0 1 15 5v1.5")
    + p("M6 6.5l.85 12.6A2 2 0 0 0 8.85 21h6.3a2 2 0 0 0 2-1.9L18 6.5")
    + p("M10 11v5.5M14 11v5.5"),
)
outline(
    "edit",
    p("M15 5l4 4") + p("M17.1 2.9a2.1 2.1 0 0 1 3 0l1 1a2.1 2.1 0 0 1 0 3L9 19l-5 1 1-5z"),
)
outline(
    "refresh",
    p("M4 12a8 8 0 0 1 13.66-5.66L20 8.5")
    + p("M20 3.5v5h-5")
    + p("M20 12a8 8 0 0 1-13.66 5.66L4 15.5")
    + p("M4 20.5v-5h5"),
)
outline(
    "rotate-ccw",
    p("M4 12a8 8 0 1 0 2.34-5.66L4 8.5")
    + p("M4 3.5v5h5"),
)
outline(
    "sliders",
    p("M4 7h8M16 7h4M4 17h3M11 17h9") + p(circle(14, 7, 2)) + p(circle(9, 17, 2)),
)
outline(
    "folder-plus",
    p(FOLDER) + p("M12 10v6M9 13h6"),
)
# Add to playlist: list lines with a trailing plus.
outline(
    "playlist-plus",
    p("M3 5.5h13M3 10.5h13M3 15.5h8") + p("M17.5 13v6M14.5 16h6"),
)
# Local storage (offline-first): a drive with an activity light.
outline(
    "drive",
    p(rrect(3, 13, 18, 7, 2.5))
    + p("M5.2 13.2 7.4 5.6A2 2 0 0 1 9.3 4.2h5.4a2 2 0 0 1 1.9 1.4l2.2 7.6")
    + p("M7 16.5h.01M10.5 16.5h.01"),
)
outline(
    "image",
    p(rrect(3, 3, 18, 18, 3)) + p(circle(8.75, 8.75, 1.75)) + p("M21 15.5l-4.6-4.6a1.5 1.5 0 0 0-2.1 0L5 20.5"),
)
outline("sun", p(circle(12, 12, 4)) + p(
    "M12 2.5v1.5M12 20v1.5M4.6 4.6l1.1 1.1M18.3 18.3l1.1 1.1M2.5 12H4M20 12h1.5M4.6 19.4l1.1-1.1M18.3 5.7l1.1-1.1"
))
outline("moon", p("M20 14.4A8 8 0 1 1 9.6 4a6.5 6.5 0 0 0 10.4 10.4z"))
outline("monitor", p(rrect(3, 4, 18, 12.5, 2.5)) + p("M8.5 20.5h7M12 16.5v4"))
outline("info", p(circle(12, 12, 9)) + p("M12 11v5.5M12 7.8h.01"))
outline("alert", p(circle(12, 12, 9)) + p("M12 7.5V13M12 16.3h.01"))
outline("globe", p(circle(12, 12, 9)) + p("M3 12h18") + p("M12 3a13.8 13.8 0 0 1 0 18a13.8 13.8 0 0 1 0-18z"))
outline("arrow-up", p("M12 19V5M6 11l6-6 6 6"))
outline("arrow-down", p("M12 5v14M6 13l6 6 6-6"))
outline("external", p("M14 4h6v6M20 4l-8.5 8.5") + p("M18 14v4a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h4"))
outline(
    "maximize",
    p("M4 9V6a2 2 0 0 1 2-2h3M15 4h3a2 2 0 0 1 2 2v3M20 15v3a2 2 0 0 1-2 2h-3M9 20H6a2 2 0 0 1-2-2v-3"),
)
outline(
    "minimize",
    p("M9 4v3a2 2 0 0 1-2 2H4M20 9h-3a2 2 0 0 1-2-2V4M15 20v-3a2 2 0 0 1 2-2h3M4 15h3a2 2 0 0 1 2 2v3"),
)
outline("window-minimize", p("M4 12h16"))
outline("window-maximize", p(rrect(4, 4, 16, 16, 2)))
outline("window-restore", p(rrect(3, 8, 13, 13, 2)) + p("M8 5a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v9a2 2 0 0 1-2 2"))
outline("copy", p(rrect(8.5, 8.5, 12.5, 12.5, 2.5)) + p("M15.5 5.5V5a2 2 0 0 0-2-2H5a2 2 0 0 0-2 2v8.5a2 2 0 0 0 2 2h.5"))
outline("palette", p(
    "M12 21a9 9 0 1 1 9-9c0 2.5-2 3.5-3.5 3.5H15a2 2 0 0 0-1.5 3.3c.5.6.3 2.2-1.5 2.2z"
) + p("M7.5 12h.01M9.5 7.5h.01M14.5 7.5h.01", stroke_width="3"))
outline("disc-play", p(circle(12, 12, 9)) + p("M10 8.8v6.4a.6.6 0 0 0 .9.5l5-3.2a.6.6 0 0 0 0-1L10.9 8.3a.6.6 0 0 0-.9.5z"))
outline("artist", p(rrect(9, 2.5, 6, 11.5, 3)) + p("M5.5 11a6.5 6.5 0 0 0 13 0") + p("M12 17.5V21.5M9 21.5h6"))
outline("wavora", p("M3.5 13.5l2.8-6.5 3.2 10 3.2-12 3.2 11 2.6-5.5 2 3"))

for name, variants in ICONS.items():
    for kind, body in variants.items():
        head = HEAD_OUTLINE if kind == "outline" else HEAD_SOLID
        d = os.path.join(OUT, kind)
        os.makedirs(d, exist_ok=True)
        with open(os.path.join(d, f"{name}.svg"), "w") as fh:
            fh.write(head + "\n  " + body.replace("/><", "/>\n  <") + "\n</svg>\n")

print(len(ICONS), "glyphs;", sum(len(v) for v in ICONS.values()), "files")
