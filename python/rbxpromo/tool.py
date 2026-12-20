"""Promo actions shared by the CLI (rbxpromo.cli) and MCP tool (rbx_promo)."""
import datetime, json, os

import rbxpaths
from rbxpromo import engine

NEEDS_ENGINE = ("probe", "reference", "voice", "transcribe", "render", "check", "styles")

def scratch_dir(kind):
    return os.path.join(rbxpaths.WORK, "promo-work", "%s-%s" % (kind, datetime.datetime.now().strftime("%Y%m%d-%H%M%S-%f")))

def _out(args, default):
    given = args.get("out")
    return rbxpaths.confine(str(given), rbxpaths.WORK, *rbxpaths.write_roots()[1:]) if given else default

def _need(args, key, what):
    v = args.get(key)
    if not v:
        raise ValueError("Give '%s': %s." % (key, what))
    return v

def do_status(args, on_progress=None):
    return engine.status()

def do_probe(args, on_progress=None):
    from rbxpromo import probe
    paths = args.get("paths") or ([args["path"]] if args.get("path") else [])
    if not paths:
        raise ValueError("Give 'paths': the clips to probe.")
    for p in paths:
        if not os.path.isfile(p):
            raise ValueError("Clip not found: %s" % p)
    engine.require_ready()
    return probe.probe(paths, _out(args, scratch_dir("probe")), on_progress)

def do_reference(args, on_progress=None):
    from rbxpromo import reference
    return reference.reference(_need(args, "path", "the saved reference video file"), _out(args, scratch_dir("reference")))

def styles_sheet(items, out_jpg, cols=4, cell=(270, 480), label=34):
    from PIL import Image, ImageDraw
    rows = (len(items) + cols - 1) // cols
    sheet = Image.new("RGB", (cols * cell[0], rows * (cell[1] + label)), (20, 20, 20))
    draw = ImageDraw.Draw(sheet)
    for i, it in enumerate(items):
        x, y = (i % cols) * cell[0], (i // cols) * (cell[1] + label)
        with Image.open(it["still"]) as im:
            sheet.paste(im.convert("RGB").resize(cell), (x, y + label))
        draw.text((x + 8, y + 10), it["name"], fill=(255, 255, 255))
    rbxpaths._atomic_to(out_jpg, lambda part: sheet.save(part, format="JPEG", quality=88))
    return out_jpg

def do_styles(args, on_progress=None):
    from rbxpromo import reference
    engine.require_ready()
    out = _out(args, os.path.join(rbxpaths.WORK, "promo-work", "styles"))
    items = reference.styles(out)
    return {"styles": items, "sheet": styles_sheet(items, os.path.join(out, "sheet_styles.jpg"))}

def do_voice(args, on_progress=None):
    from rbxpromo import audio
    text = _need(args, "text", "the words to speak")
    out = _out(args, os.path.join(scratch_dir("voice"), "voice.wav"))
    os.makedirs(os.path.dirname(os.path.abspath(out)), exist_ok=True)
    kw = {}
    if args.get("voice"):
        kw["voice"] = args["voice"]
    if args.get("tone"):
        kw["tone"] = args["tone"]
    if args.get("seed") is not None:
        kw["seed"] = int(args["seed"])
    if args.get("best_of") is not None:
        kw["best_of"] = int(args["best_of"])
    return audio.voice(text, out, **kw)

def do_transcribe(args, on_progress=None):
    from rbxpromo import audio
    path = _need(args, "path", "the voice or music file")
    if not os.path.isfile(path):
        raise ValueError("File not found: %s" % path)
    engine.require_ready()
    return audio.transcribe(path, args.get("lang") or "en")

def do_render(args, on_progress=None):
    from rbxpromo import render
    return render.render(_need(args, "recipe", "the path of the promo.json recipe"), _out(args, None), on_progress)

def do_check(args, on_progress=None):
    from rbxpromo import check
    from rbxpromo.recipe import load_recipe
    video = _need(args, "path", "the rendered promo.mp4")
    folder = os.path.dirname(os.path.abspath(video))
    layout, recipe = args.get("layout") or os.path.join(folder, "layout.json"), args.get("recipe") or os.path.join(folder, "promo.json")
    for what, p in (("layout", layout), ("recipe", recipe)):
        if not os.path.isfile(p):
            raise ValueError("The %s file %s does not exist. Check a video that render made (its folder holds both), "
                             "or pass 'recipe'%s." % (what, p, " and 'layout'" if what == "layout" else ""))
    engine.require_ready()
    with open(layout, encoding="utf-8") as f:
        lay = json.load(f)
    return check.check(video, lay, load_recipe(recipe))

def do_guide_list(args, on_progress=None):
    from rbxpromo import guides
    return {"guides": guides.list_guides()}

def do_guide_create(args, on_progress=None):
    from rbxpromo import guides
    return {"guide": guides.create_from_references(
        name=args.get("name") or "",
        prompt=args.get("prompt") or args.get("text") or "",
        references=args.get("references") or [],
        rules=args.get("rules") if isinstance(args.get("rules"), dict) else None,
        auto_learn=bool(args.get("auto_learn", False)),
        saved_from=args.get("saved_from") or args.get("title") or "",
        emit_receipt=True,
    )}

def do_guide_learn(args, on_progress=None):
    from rbxpromo import guides
    gid = _need(args, "guide_id", "the style guide id to refine")
    out = guides.learn_from_short(
        gid,
        lesson=args.get("lesson") or args.get("text") or "",
        rules_patch=args.get("rules") if isinstance(args.get("rules"), dict) else None,
        source_title=args.get("title") or "",
        references=args.get("references") or [],
    )
    if not out:
        raise ValueError("No style guide called %r." % gid)
    return {"guide": out}

def do_guide_delete(args, on_progress=None):
    from rbxpromo import guides
    gid = _need(args, "guide_id", "the style guide id to remove")
    return {"deleted": guides.delete_guide(gid), "id": gid}

def do_guide_restore(args, on_progress=None):
    from rbxpromo import guides
    gid = _need(args, "guide_id", "the style guide id to restore")
    out = guides.restore_guide(gid)
    if not out:
        raise ValueError("No deleted style guide called %r." % gid)
    return {"guide": out}

def do_connections(args, on_progress=None):
    from rbxpromo import publish
    return {"connections": publish.list_connections()}

def do_schedule(args, on_progress=None):
    from rbxpromo import publish
    accts = args.get("accounts")
    publish_at = _need(args, "publish_at", "ISO-8601 publish timestamp (e.g. 2026-12-18T17:00:00Z)")
    common = dict(
        publish_at=publish_at,
        short_id=args.get("short_id") or "",
        video_path=args.get("path") or "",
        title=args.get("title") or "",
        caption=args.get("caption") or "",
        chat_id=args.get("chat_id") or os.environ.get("RBXKIT_AGENT_ID", ""),
        video_url=args.get("video_url") or "",
        tiktok_mode=args.get("tiktok_mode") or "inbox",
    )
    if isinstance(accts, list) and accts:
        deduped = list(dict.fromkeys(str(a).strip() for a in accts if str(a or "").strip()))
        if not deduped:
            raise ValueError("Give at least one connected account id in 'accounts'.")
        # Validate every target account upfront so an invalid later account never leaves partial uploads behind.
        publish.parse_publish_at(publish_at)
        for aid in deduped:
            publish.validate_account(account=aid)
        created = [publish.schedule_short(account=aid, **common) for aid in deduped]
        return {"scheduled": created[0], "items": created}
    account = args.get("account") or ""
    platform = args.get("platform") or ""
    if not account and not platform:
        raise ValueError("Give 'account' / 'accounts' or 'platform' (youtube, instagram, or tiktok).")
    item = publish.schedule_short(platform=platform, account=account, **common)
    return {"scheduled": item}

def do_scheduled_list(args, on_progress=None):
    from rbxpromo import publish
    return {"items": publish.list_scheduled(args.get("chat_id") or "")}

def do_schedule_cancel(args, on_progress=None):
    from rbxpromo import publish
    sid = _need(args, "id", "the scheduled upload id to cancel")
    return {"cancelled": publish.cancel_scheduled(sid), "id": sid}

def do_run_due(args, on_progress=None):
    from rbxpromo import publish
    return publish.run_due_schedules()

def do_refresh_stats(args, on_progress=None):
    from rbxpromo import publish
    return publish.refresh_stats()

def do_explainer(args, on_progress=None):
    from rbxpromo import director
    return director.execute(director.prepare(args), on_progress)


def do_production(args, on_progress=None):
    from rbxpromo import director
    return director.inspect(args)


def do_cancel(args, on_progress=None):
    from rbxpromo import director
    return director.cancel(args)


def do_music(args,on_progress=None):
    from rbxpromo import soundtrack
    return soundtrack.generate("music",args)

def do_effect(args,on_progress=None):
    from rbxpromo import soundtrack
    return soundtrack.generate("sound_effect",args)

ACTIONS = {
    "music": do_music, "sound_effect": do_effect,
    "explainer": do_explainer, "production": do_production, "production_cancel": do_cancel,
    "status": do_status, "probe": do_probe, "reference": do_reference, "styles": do_styles, "voice": do_voice,
    "transcribe": do_transcribe, "render": do_render, "check": do_check,
    "guide_list": do_guide_list, "guide_create": do_guide_create, "guide_learn": do_guide_learn, "guide_delete": do_guide_delete, "guide_restore": do_guide_restore,
    "connections": do_connections, "schedule": do_schedule, "scheduled_list": do_scheduled_list,
    "schedule_cancel": do_schedule_cancel, "run_due": do_run_due, "refresh_stats": do_refresh_stats,
}

def problems_text(e):
    from rbxpromo.explainer import Invalid
    if isinstance(e, Invalid):
        return json.dumps({"field": e.field, "repair": e.repair})
    from rbxpromo.recipe import RecipeError
    if isinstance(e, RecipeError):
        return ("The recipe has %d problem%s:\n" % (len(e.problems), "" if len(e.problems) == 1 else "s")
                + "\n".join("- " + p for p in e.problems))
    return str(e)
