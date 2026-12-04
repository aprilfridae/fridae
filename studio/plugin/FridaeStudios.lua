-- Fridae link: the Studio side of the Fridae app.
--
-- What it does, and all it does:
--   * tells the app what is selected in Studio, so "this" and "the selected part" mean something to the agent
--   * forwards errors and warnings from the output (edit mode and playtests) to the app
--   * keeps track of the undo steps the agent's work adds, and remembers every script's text at the
--     start of a turn, so the app can undo a whole turn (script edits are not in Studio's own undo)
--   * shows a small panel with what the app's chats are doing
-- It talks only to the Fridae app on this computer (127.0.0.1), with a secret that the app
-- wrote into this file when it installed it. It never runs code sent to it: the app can only ask
-- for the fixed actions in `handle` below.

local TOKEN = "{{TOKEN}}"
local PORT = "{{PORT}}"
local VERSION = "{{VERSION}}"

local HttpService = game:GetService("HttpService")
local RunService = game:GetService("RunService")
local LogService = game:GetService("LogService")
local Selection = game:GetService("Selection")
local ChangeHistoryService = game:GetService("ChangeHistoryService")

local URL = "http://127.0.0.1:" .. PORT .. "/plugin/sync"
local DM = "Edit"
if RunService:IsRunning() then
	DM = RunService:IsServer() and "Server" or "Client"
end
local EDIT = DM == "Edit"

-- Every connection is kept here so an unload (a plugin update) lets go of all of them.
local connections = {}
local function connect(signal, fn)
	local c = signal:Connect(fn)
	table.insert(connections, c)
	return c
end

local alive = true
plugin.Unloading:Connect(function()
	alive = false
	for _, c in ipairs(connections) do
		c:Disconnect()
	end
	connections = {}
end)

-- ------------------------------------------------------------------ output
local logs = {}
local OWN = "[Fridae]"
local inLongPoll, wasConnectedNow, pushQueued = false, false, false
local schedulePush
connect(LogService.MessageOut, function(message, kind)
	local level = kind == Enum.MessageType.MessageError and "error" or kind == Enum.MessageType.MessageWarning and "warning" or nil
	if not level or string.find(message, OWN, 1, true) then
		return
	end
	if #logs >= 100 then
		table.remove(logs, 1)
	end
	table.insert(logs, { level = level, text = string.sub(message, 1, 600), t = os.time() })
	if EDIT and schedulePush then
		schedulePush()
	end
end)

-- --------------------------------------------------------------- selection
local selectionDirty = true
local selectionVersion = 1
local selectionAcked = 0
local function describeSelection()
	local list, items = Selection:Get(), {}
	for i = 1, math.min(#list, 12) do
		local inst = list[i]
		local item = { path = inst:GetFullName(), class = inst.ClassName }
		if inst:IsA("BasePart") then
			local s, p = inst.Size, inst.Position
			item.detail = string.format("size %.1f x %.1f x %.1f at %.0f, %.0f, %.0f", s.X, s.Y, s.Z, p.X, p.Y, p.Z)
		elseif inst:IsA("Model") then
			local ok, size = pcall(function()
				return inst:GetExtentsSize()
			end)
			if ok then
				item.detail = string.format("about %.1f x %.1f x %.1f studs, %d parts inside", size.X, size.Y, size.Z, #inst:GetDescendants())
			end
		elseif inst:IsA("LuaSourceContainer") then
			item.detail = "script"
		elseif inst:IsA("GuiObject") then
			item.detail = string.format("%d x %d pixels on screen", inst.AbsoluteSize.X, inst.AbsoluteSize.Y)
		end
		table.insert(items, item)
	end
	return { count = #list, items = items }
end
if EDIT then
	connect(Selection.SelectionChanged, function()
		selectionVersion += 1
		selectionDirty = true
		if schedulePush then
			schedulePush()
		end
	end)
end

-- ---------------------------------------------------------- the undo stack
-- Each change the agent makes through Studio's own connector becomes one undo step named
-- "Assistant <n>". They are noted here as they appear, so a whole turn can be undone and
-- nothing else: undoing stops as soon as the next step is not one of these.
local steps = {}
local function now()
	return DateTime.now().UnixTimestampMillis / 1000
end
local reverting = false
-- steps taken off the list by Ctrl+Z, newest last, so Ctrl+Y can put one back with the time it first had
local undoneSteps = {}
local function topUndo()
	local can, name = ChangeHistoryService:GetCanUndo()
	return can and name or nil
end
if EDIT then
	connect(ChangeHistoryService.OnRecordingFinished, function(name, _displayName, _identifier, operation)
		if type(name) ~= "string" or string.sub(name, 1, 10) ~= "Assistant " then
			return
		end
		if operation ~= Enum.FinishRecordingOperation.Commit then
			return
		end
		if topUndo() ~= name then
			return
		end
		if steps[#steps] == nil or steps[#steps].name ~= name then
			table.insert(steps, { name = name, t = now() })
			if #steps > 6000 then
				table.remove(steps, 1)
			end
			-- a new step ends any redo
			table.clear(undoneSteps)
		end
	end)
	connect(ChangeHistoryService.OnUndo, function(name)
		if not reverting and steps[#steps] and steps[#steps].name == name then
			table.insert(undoneSteps, table.remove(steps))
			if #undoneSteps > 200 then
				table.remove(undoneSteps, 1)
			end
		end
	end)
	-- Ctrl+Y after Ctrl+Z puts the step back in Studio's history, so it goes back in the list too
	connect(ChangeHistoryService.OnRedo, function(name)
		if not reverting and type(name) == "string" and string.sub(name, 1, 10) == "Assistant " then
			local back = undoneSteps[#undoneSteps]
			if back and back.name == name then
				table.remove(undoneSteps)
			else
				back = { name = name, t = now() }
			end
			table.insert(steps, back)
			if #steps > 6000 then
				table.remove(steps, 1)
			end
		end
	end)
end

-- Script edits never reach Studio's undo history, so the text of every script is remembered when a
-- turn begins and put back on undo. Kept in memory only, for the last few turns. Checkpoints (the start
-- of an overnight or studio run, and each finished stage of a studio run) are pinned: the newest
-- MAX_PINS are kept, so a run can be undone to any of its recent checkpoints while Studio stays open.
-- Before an undo puts scripts back, the app asks for every script's text ("sources") and saves it to disk.
local ScriptEditorService = game:GetService("ScriptEditorService")
-- the same services the app's own save of every script reads, so an undo can put back a script in any of them
local SCRIPT_ROOTS = { "Workspace", "ReplicatedFirst", "ReplicatedStorage", "ServerScriptService", "ServerStorage", "StarterGui",
	"StarterPack", "StarterPlayer", "Lighting", "SoundService", "Teams", "Chat", "TextChatService",
	"LocalizationService", "MaterialService", "TestService" }
-- what the script editor shows (text being typed included via FindScriptDocument / GetEditorSource), else the saved source
local function scriptText(d)
	local okDoc, doc = pcall(function()
		return ScriptEditorService:FindScriptDocument(d)
	end)
	if okDoc and doc then
		local okT, text = pcall(function()
			return doc:GetText()
		end)
		if okT and type(text) == "string" then
			return text
		end
	end
	local okEd, edSrc = pcall(function()
		return ScriptEditorService:GetEditorSource(d)
	end)
	if okEd and type(edSrc) == "string" then
		return edSrc
	end
	local okS, src = pcall(function()
		return d.Source
	end)
	if okS and type(src) == "string" then
		return src
	end
	return nil
end

-- Incremental LuaSourceContainer registry per root service (avoids full GetDescendants() scans over large Workspace trees)
local knownScripts = {}
local function getScripts(root)
	local bucket = knownScripts[root]
	if bucket then
		return bucket
	end
	bucket = {}
	knownScripts[root] = bucket
	for _, d in ipairs(root:GetDescendants()) do
		if d:IsA("LuaSourceContainer") then
			bucket[d] = true
		end
	end
	connect(root.DescendantAdded, function(d)
		if d:IsA("LuaSourceContainer") then
			bucket[d] = true
		end
	end)
	connect(root.DescendantRemoving, function(d)
		bucket[d] = nil
	end)
	return bucket
end

local snapshots = {}
local pins = {}
local MAX_PINS = 24
local function snapshot(since, pin)
	local sources = {}
	for _, name in ipairs(SCRIPT_ROOTS) do
		local okR, root = pcall(function()
			return game:FindService(name)
		end)
		if okR and root then
			for d in pairs(getScripts(root)) do
				if d:IsDescendantOf(root) then
					local src = scriptText(d)
					if src then
						sources[d] = src
					end
				end
			end
		end
	end
	if pin then
		table.insert(pins, { since = since, sources = sources })
		while #pins > MAX_PINS do
			table.remove(pins, 1)
		end
		return
	end
	table.insert(snapshots, { since = since, sources = sources })
	while #snapshots > 8 do
		table.remove(snapshots, 1)
	end
end

-- the checkpoint pinned at exactly this moment, if Studio still has it (a restart loses every pin)
local function pinAt(at)
	for _, p in ipairs(pins) do
		if math.abs(p.since - at) < 0.001 then
			return p
		end
	end
	return nil
end

local function restoreScripts(since, snap)
	-- a turn's undo: the oldest snapshot taken at or after the moment asked for, the state when that turn began
	-- (a checkpoint's undo passes its own pin)
	if not snap then
		local all = table.clone(snapshots)
		for _, p in ipairs(pins) do
			table.insert(all, p)
		end
		for _, s in ipairs(all) do
			if s.since >= since and (not snap or s.since < snap.since) then
				snap = s
			end
		end
	end
	if not snap then
		return 0, false
	end
	local restored = 0
	for inst, src in pairs(snap.sources) do
		if inst:IsDescendantOf(game) then
			-- the text as the editor holds it, the same as what the snapshot took, so an open unsaved edit is compared fairly
			local ok, now = pcall(scriptText, inst)
			if ok and now ~= src then
				local done = pcall(function()
					ScriptEditorService:UpdateSourceAsync(inst, function()
						return src
					end)
				end)
				if not done then
					done = pcall(function()
						inst.Source = src
					end)
				end
				if done then
					restored += 1
				end
			end
		end
	end
	return restored, true
end

-- `exact`: undo back to the checkpoint pinned at `since`. Without that pin (Studio restarted since), nothing
-- is touched and the answer says so (no_snapshot).
local function revert(since, exact)
	local pin = exact and pinAt(since) or nil
	if exact and not pin then
		return { undone = 0, left = 0, scripts = 0, had_snapshot = false, no_snapshot = true }
	end
	local undone, blocked = 0, nil
	reverting = true
	-- inside pcall, so `reverting` is always turned off again, even when Studio's Undo errors
	local okLoop, loopErr = pcall(function()
		while undone < 6000 do
			local last = steps[#steps]
			if not last or last.t < since then
				break
			end
			local top = topUndo()
			if top ~= last.name then
				blocked = top or "nothing to undo"
				break
			end
			ChangeHistoryService:Undo()
			table.remove(steps)
			undone += 1
			task.wait() -- one frame, so the history is up to date before the next check (a night can be thousands of steps)
		end
	end)
	reverting = false
	if not okLoop then
		blocked = "undo failed: " .. tostring(loopErr)
	end
	local left = 0
	for _, s in ipairs(steps) do
		if s.t >= since then
			left += 1
		end
	end
	-- scripts go back only when the undo was not cut short, so the place is never left half way
	local scripts, had = 0, false
	if not blocked then
		scripts, had = restoreScripts(since, pin)
	end
	return { undone = undone, blocked = blocked, left = left, scripts = scripts, had_snapshot = had }
end

-- Every script's text, for the app to save to disk before an undo puts scripts back: the same shape as
-- rbxproject's COLLECT (path of names and sibling indexes, class, source), in pages of about `budget` bytes,
-- so no single sync body grows too big. The list is made on the first page and kept for the rest.
local SOURCE_SERVICES = SCRIPT_ROOTS
-- the app refuses a sync body over 2 MB, and a script is sent JSON-escaped (every quote, backslash and new line
-- grows), so what is measured is the encoded size, kept well under that limit
local MAX_SOURCE = 1900000
local function encodedSize(text)
	local ok, encoded = pcall(function()
		return HttpService:JSONEncode({ text })
	end)
	-- {"text"} is wrapped in [" and "]: 4 characters
	return ok and #encoded - 4 or nil
end
local collected = nil
local function collectScripts()
	local index = {}
	local function sibling(inst)
		if not index[inst] then
			local n, name = 0, inst.Name
			for _, c in ipairs(inst.Parent:GetChildren()) do
				if c.Name == name then
					n += 1
					index[c] = n
				end
			end
		end
		return index[inst]
	end
	local out = {}
	for _, sname in ipairs(SOURCE_SERVICES) do
		local ok, svc = pcall(function()
			return game:FindService(sname)
		end)
		if ok and svc then
			for d in pairs(getScripts(svc)) do
				if d:IsDescendantOf(svc) then
					local path, cur = {}, d
					while cur ~= svc do
						table.insert(path, 1, { cur.Name, sibling(cur) })
						cur = cur.Parent
					end
					table.insert(path, 1, { sname, 1 })
					local item = { p = path, c = d.ClassName, k = #d:GetChildren() > 0 }
					local src = scriptText(d)
					local size = src and encodedSize(src)
					if src and not size then
						item.unreadable = true
					elseif size and size > MAX_SOURCE then
						-- one page must stay under the app's 2 MB limit on a sync body, so a script this big is named but not sent
						item.unreadable = true
						item.too_large = size
						item.note = "too large to send to the app (" .. size .. " bytes once encoded, the limit is " .. MAX_SOURCE .. ")"
						warn("Fridae: " .. d:GetFullName() .. " is " .. item.note .. "; its text is not saved before an undo")
					elseif src then
						item.s = src
						item.enc = size
					else
						item.unreadable = true
					end
					if d.ClassName == "Script" then
						pcall(function()
							item.r = d.RunContext.Name
						end)
					end
					pcall(function()
						if d.Enabled == false then
							item.off = true
						end
					end)
					table.insert(out, item)
				end
			end
		end
	end
	return out
end
local function sources(command)
	local from = math.max(1, math.floor(tonumber(command.from) or 1))
	local budget = tonumber(command.budget) or 400000
	if from == 1 or not collected or collected.token ~= command.token then
		collected = { token = command.token, items = collectScripts() }
	end
	local items, page, size, i = collected.items, {}, 0, from
	while i <= #items do
		local n = (items[i].enc or #(items[i].s or "")) + 200
		if #page > 0 and size + n > budget then
			break
		end
		table.insert(page, items[i])
		size += n
		i += 1
	end
	local nextFrom = nil
	if i <= #items then
		nextFrom = i
	else
		collected = nil
	end
	return { place = { name = game.Name, id = game.PlaceId, universe = game.GameId }, scripts = page, total = #items, next = nextFrom }
end

-- the only things the app can ask for
local function handle(command)
	if command.kind == "begin" and EDIT then
		snapshot(tonumber(command.since) or now(), command.pin == true)
		return { ok = true }
	elseif command.kind == "revert" and EDIT then
		return revert(tonumber(command.since) or now(), command.exact == true)
	elseif command.kind == "has_pin" and EDIT then
		-- not pinned: Studio restarted since, or the checkpoint is older than the newest MAX_PINS ("full")
		return { pinned = pinAt(tonumber(command.at) or -1) ~= nil, full = #pins >= MAX_PINS, oldest = pins[1] and pins[1].since or nil }
	elseif command.kind == "sources" and EDIT then
		return sources(command)
	elseif command.kind == "count" and EDIT then
		local n = 0
		for _, s in ipairs(steps) do
			if s.t >= (tonumber(command.since) or 0) then
				n += 1
			end
		end
		return { steps = n }
	end
	return { error = "unknown request" }
end

-- -------------------------------------------------------------- the panel
local statusLine, agentLines, widget
local lastConnectedState, lastReplyData = false, {}
local paint
if EDIT then
	local toolbar = plugin:CreateToolbar("Fridae")
	local button = toolbar:CreateButton("Fridae", "Show what the Fridae app is doing", "")
	button.ClickableWhenViewportHidden = true
	widget = plugin:CreateDockWidgetPluginGui("FridaeStudiosPanel", DockWidgetPluginGuiInfo.new(Enum.InitialDockState.Float, false, false, 280, 200, 220, 120))
	widget.Title = "Fridae"
	widget.Name = "FridaeStudiosPanel"
	local frame = Instance.new("Frame")
	frame.Size = UDim2.fromScale(1, 1)
	frame.BackgroundColor3 = Color3.fromRGB(12, 12, 13)
	frame.BorderSizePixel = 0
	frame.Parent = widget
	local pad = Instance.new("UIPadding")
	pad.PaddingLeft, pad.PaddingRight, pad.PaddingTop, pad.PaddingBottom = UDim.new(0, 12), UDim.new(0, 12), UDim.new(0, 10), UDim.new(0, 10)
	pad.Parent = frame
	local function label(y, height, color, size)
		local l = Instance.new("TextLabel")
		l.BackgroundTransparency = 1
		l.Position = UDim2.fromOffset(0, y)
		l.Size = UDim2.new(1, 0, 0, height)
		l.Font = Enum.Font.BuilderSans
		l.TextSize = size
		l.TextColor3 = color
		l.TextXAlignment = Enum.TextXAlignment.Left
		l.TextYAlignment = Enum.TextYAlignment.Top
		l.TextWrapped = true
		l.Text = ""
		l.Parent = frame
		return l
	end
	statusLine = label(0, 34, Color3.fromRGB(236, 236, 238), 14)
	agentLines = label(40, 400, Color3.fromRGB(150, 150, 156), 13)
	statusLine.Text = "Looking for the app..."
	connect(button.Click, function()
		widget.Enabled = not widget.Enabled
		if widget.Enabled then
			paint(lastConnectedState, lastReplyData)
		end
	end)
end

paint = function(connected, reply)
	lastConnectedState, lastReplyData = connected, reply
	if not statusLine or (widget and not widget.Enabled) then
		return
	end
	if not connected then
		statusLine.Text = "The Fridae app is not open."
		agentLines.Text = "Open it and this connects by itself."
		return
	end
	local sel = #Selection:Get()
	statusLine.Text = "Connected to the app." .. (sel > 0 and ("  " .. sel .. " selected") or "")
	local lines = {}
	for _, a in ipairs(reply.agents or {}) do
		table.insert(lines, (a.busy and "> " or "  ") .. tostring(a.name) .. (a.busy and ("  -  " .. tostring(a.now or "working")) or ""))
	end
	agentLines.Text = #lines > 0 and table.concat(lines, "\n") or "No chats yet."
end

-- ------------------------------------------------------------------ the link
local results = {}
local MAX_RESULTS = 200
local syncSeq = 0
local pushInFlight = false
local function restoreLogs(sentLogs)
	for i = #sentLogs, 1, -1 do
		table.insert(logs, 1, sentLogs[i])
	end
	while #logs > 100 do
		table.remove(logs, 1)
	end
end

local function sync(longWait)
	syncSeq += 1
	local mySeq = syncSeq
	local body = { dm = DM, version = VERSION, place = { name = game.Name, id = game.PlaceId }, logs = logs, results = results }
	local sentSelectionVer = nil
	if EDIT then
		if selectionDirty then
			sentSelectionVer = selectionVersion
			selectionDirty = false
			body.selection = describeSelection()
		end
		body.undo_top = topUndo()
	end
	local sentLogs, sentResults = logs, results
	logs, results = {}, {}
	local okBody, encoded = pcall(function()
		return HttpService:JSONEncode(body)
	end)
	if not okBody then
		-- Something in the body cannot be encoded. Drop unencodable logs and replace results with an error the app can read.
		for _, r in ipairs(sentResults) do
			table.insert(results, { id = r.id, ok = false, result = { error = "the answer could not be encoded" } })
		end
		if sentSelectionVer and selectionAcked < sentSelectionVer then
			selectionDirty = true
		end
		return false, nil
	end
	local targetUrl = (longWait and longWait > 0) and (URL .. "?wait=" .. tostring(longWait)) or URL
	local ok, response = pcall(function()
		return HttpService:RequestAsync({
			Url = targetUrl,
			Method = "POST",
			Headers = { ["Content-Type"] = "application/json", ["X-Fridae"] = TOKEN },
			Body = encoded,
		})
	end)
	if not ok or not response.Success then
		-- keep what was not delivered, so nothing is lost while the app is closed
		restoreLogs(sentLogs)
		for i = #sentResults, 1, -1 do
			table.insert(results, 1, sentResults[i])
		end
		while #results > MAX_RESULTS do
			table.remove(results, 1)
		end
		if sentSelectionVer and selectionAcked < sentSelectionVer then
			selectionDirty = true
		end
		return false, nil
	end
	if sentSelectionVer and sentSelectionVer > selectionAcked then
		selectionAcked = sentSelectionVer
	end
	if mySeq ~= syncSeq then
		return true, {}
	end
	local decoded
	pcall(function()
		decoded = HttpService:JSONDecode(response.Body)
	end)
	return true, decoded or {}
end

local function pushDirtyNow()
	if pushInFlight or not alive or not EDIT or (#logs == 0 and not selectionDirty) then
		return
	end
	pushInFlight = true
	local body = { dm = DM, version = VERSION, place = { name = game.Name, id = game.PlaceId }, logs = logs, results = {} }
	local sentSelectionVer = nil
	if selectionDirty then
		sentSelectionVer = selectionVersion
		selectionDirty = false
		body.selection = describeSelection()
	end
	local sentLogs = logs
	logs = {}
	local okBody, encoded = pcall(function()
		return HttpService:JSONEncode(body)
	end)
	if not okBody then
		restoreLogs(sentLogs)
		if sentSelectionVer and selectionAcked < sentSelectionVer then
			selectionDirty = true
		end
		pushInFlight = false
		return
	end
	local ok, response = pcall(function()
		return HttpService:RequestAsync({
			Url = URL .. "?push=1",
			Method = "POST",
			Headers = { ["Content-Type"] = "application/json", ["X-Fridae"] = TOKEN },
			Body = encoded,
		})
	end)
	pushInFlight = false
	if not ok or not response.Success then
		restoreLogs(sentLogs)
		if sentSelectionVer and selectionAcked < sentSelectionVer then
			selectionDirty = true
		end
	elseif sentSelectionVer and sentSelectionVer > selectionAcked then
		selectionAcked = sentSelectionVer
	end
end

schedulePush = function()
	if not alive or not EDIT or not inLongPoll or not wasConnectedNow or pushQueued then
		return
	end
	pushQueued = true
	task.delay(0.25, function()
		pushQueued = false
		if inLongPoll and wasConnectedNow then
			pushDirtyNow()
		end
	end)
end

task.spawn(function()
	local wasConnected = nil
	while alive do
		-- a playtest's server and client only speak up when they have something to report
		local quiet = not EDIT and #logs == 0
		local wait = 1
		if not quiet then
			local longWait = (EDIT and wasConnected and #results == 0 and #logs == 0 and not selectionDirty) and 5 or 0
			inLongPoll = longWait > 0
			local asked = os.clock()
			local connected, reply = sync(longWait)
			inLongPoll = false
			if connected then
				local commands = reply.commands or {}
				for _, command in ipairs(commands) do
					local ok, result = pcall(handle, command)
					table.insert(results, { id = command.id, ok = ok, result = ok and result or { error = tostring(result) } })
				end
				-- answers and a new selection go back at once; output waits a moment (a playtest a second, as before),
				-- so a script spamming errors never runs past Roblox's limit on web requests
				if #results > 0 or (EDIT and selectionDirty) then
					wait = 0
				elseif #logs > 0 then
					wait = EDIT and 0.2 or 1
				elseif EDIT then
					-- a wait that came back at once with nothing (the app closing, or an older app that never holds the
					-- request) keeps the old quarter-second pace instead of asking again straight away
					wait = (longWait > 0 and #commands == 0 and os.clock() - asked < 1) and 0.25 or 0.05
				end
			else
				wait = 4
			end
			if connected ~= wasConnected or (EDIT and widget and widget.Enabled) then
				paint(connected, reply or {})
			end
			wasConnected = connected
			wasConnectedNow = connected == true
		end
		if wait > 0 then
			task.wait(wait)
		end
	end
end)
