"""Camera moves for each GIF: f(marks, length, w, h) -> [(start, dur, zoom, x, y)], x/y in the page's CSS px.
The first entry is where the camera starts; every later one glides there from wherever the camera is. Each GIF ends
where it began (zoom 1, centred), so the loop has no seam."""


def m(marks, name, dt=0.0):
    t, x, y = marks[name]
    return t + dt, x, y


def chat(marks, length, w, h):
    mid = (w / 2, h / 2)
    t_proj, px, py = m(marks, "proj:go", -0.35)
    t_box, bx, by = m(marks, "box:go", -0.1)
    t_sent, _, _ = m(marks, "sent")
    side_x = 116
    # short moves and real holds: a GIF only stays small while the picture holds still
    return [
        (0, 0, 1.0, *mid),
        (t_proj, 1.0, 1.9, side_x + 120, py + 60),           # in on the sidebar as the project opens
        (t_box, 1.1, 1.75, bx, by - 70),                     # across to the message box for the typing
        (t_sent + 0.3, 1.1, 1.3, w * 0.6, h * 0.58),         # back a little to watch the steps and the reply
        (length - 1.5, 1.2, 1.0, *mid),                      # out to the whole window for the loop
    ]


def mapview(marks, length, w, h):
    mid = (w / 2, h / 2)
    t_drag, dx, dy = m(marks, "drag", -0.2)
    t_zoom, zx, zy = m(marks, "zoom", -0.1)
    t_kn, kx, ky = m(marks, "knowledge:go", -0.3)
    t_kd, _, _ = m(marks, "knowledge", 0.6)
    return [
        (0, 0, 1.0, *mid),
        (t_drag, 1.8, 1.25, w * 0.58, h * 0.52),
        (t_zoom, 1.6, 1.45, zx, zy),
        (t_kn, 1.2, 1.6, kx + 160, ky + 40),
        (t_kd, 2.0, 1.15, w * 0.58, h * 0.5),
        (length - 1.9, 1.7, 1.0, *mid),
    ]


def settings(marks, length, w, h):
    mid = (w / 2, h / 2)
    at = lambda name, dt: m(marks, name, dt)[0]
    return [
        (0, 0, 1.0, *mid),
        (at("appearance:go", -0.3), 1.1, 1.45, 430, 270),    # the theme cards
        (at("theme1:go", -0.2), 1.1, 1.55, 640, 300),
        (at("connections:go", -0.3), 1.1, 1.35, 560, 330),   # Connections
        (at("tab1:go", -0.2), 1.1, 1.5, 720, 330),           # both computers' tabs in view
        (at("back:go", -0.1), 1.2, 1.0, *mid),               # back out for the loop
    ]


def palette(marks, length, w, h):
    mid = (w / 2, h / 2)
    t_open, _, _ = m(marks, "open", -0.1)
    t_pick, _, _ = m(marks, "picked", 0.2)
    return [
        (0, 0, 1.0, *mid),
        (t_open, 1.0, 1.4, w * 0.55, h * 0.36),
        (t_pick, 1.0, 1.2, w * 0.55, h * 0.45),
        (length - 1.9, 1.7, 1.0, *mid),
    ]
