-- Vet an inserted asset before trusting it. Run with execute_luau (Edit datamodel).
-- Reads only: nothing is changed. Set TARGET to the instance's path, then run.
-- Returns JSON: verdict "clean" | "review" | "dangerous", the reasons, every
-- script with its line count and flags, instance totals, and any welds or
-- constraints that reach outside the model.
--   dangerous: require(<asset id>) in any spelling, loadstring, LinkedSource, obfuscated source
--   review:    getfenv/setfenv, HttpService requests, purchase prompts, TeleportService, InsertService,
--              DataStores, PackageLink, very long lines, scripts in odd places, links to outside
-- A "clean" verdict means none of these patterns were found, not that the code was understood: read
-- any script you are going to keep.
local TARGET = "Workspace.Model"   -- e.g. "Workspace.Free Tree" or "ServerStorage.Kit.Sword"

local function resolve(path)
	local cur = game
	for name in string.gmatch(path, "[^%.]+") do
		if cur == game and name == "game" then continue end
		local nxt = cur:FindFirstChild(name)
		if not nxt and cur == game then
			pcall(function() nxt = game:FindService(name) end)
			if not nxt and string.lower(name) == "workspace" then nxt = workspace end
		end
		if not nxt then return nil, name end
		cur = nxt
	end
	return cur
end

local root, missing = resolve(TARGET)
if not root then return "not found: no '" .. tostring(missing) .. "' on the way to " .. TARGET end
if root == game then return "set TARGET to the asset's path, not the whole game" end

-- { what to report, severity, patterns }
-- Each pattern is tried on the source as written, with joined strings put together ("Http".."Service" becomes
-- "HttpService"), and with comments taken out and spacing tidied (so `require ( (123) )` is seen as `require((123))`).
local CHECKS = {
	{ "require(<asset id>): loads code from outside the place", "dangerous",
		-- require followed by a number in any spelling (123, 0x7B, 0b1111011, +123, ((123))) or by tonumber(...).
		-- A name such as ___Module does not start with a digit, so it is not caught.
		{ "require%s*%(+[%s%(%+%-]*%d", "require%s*%([^%)\n]*tonumber",
			"pcall%s*%(%s*require", "task%.spawn%s*%(%s*require", "spawn%s*%(%s*require" } },
	{ "loadstring: runs code built at run time", "dangerous", { "loadstring" } },
	{ "getfenv: reaches into the script environment", "review", { "getfenv" } },
	{ "setfenv: replaces the script environment", "review", { "setfenv" } },
	{ "HttpService requests: talks to outside servers", "review",
		{ "GetAsync", "PostAsync", "RequestAsync", "HttpEnabled" }, "HttpService" },   -- only when HttpService is named too
	{ "MarketplaceService prompt: asks players to buy something", "review",
		{ "PromptPurchase", "PromptProductPurchase", "PromptGamePassPurchase", "PromptSubscriptionPurchase",
			"PromptBundlePurchase", "PromptPremiumPurchase", "PromptBulkPurchase" } },
	{ "TeleportService: can move players to another place", "review", { "TeleportService" } },
	{ "InsertService: can load other assets", "review", { "InsertService", "LoadAsset" } },
	{ "DataStore use: reads or writes saved data", "review", { "DataStoreService", "GetDataStore", "GetOrderedDataStore", "GetGlobalDataStore" } },
}
local SPOOF = { Weld = true, Mesh = true, Part = true, Decal = true, Motor6D = true, Snap = true, Texture = true,
	TouchInterest = true, Attachment = true, Humanoid = true, Smoke = true, Fire = true, Sound = true, Joint = true }
local ODD_PARENTS = { "JointInstance", "Constraint", "WeldConstraint", "Attachment", "Decal", "DataModelMesh", "Sound",
	"ValueBase", "ParticleEmitter", "Light", "Fire", "Smoke", "Sparkles", "Humanoid", "Beam", "Trail" }
local HEX_RUN = string.rep("%x", 120)

-- The source with its comments taken out, in one pass that knows "...", '...', [[...]], [=[...]=] and `...` (a `...` string
-- may hold {code}, which is walked as code). A comment is replaced by one space, so `require --[[x]] (1)` still reads
-- as require (1). With blank set, what is inside each string is dropped too (its quotes stay), so the words in a
-- string are never mistaken for code.
local function withoutComments(src, blank)
	local n = #src
	local function run(i, inBraces)
		local out, depth = {}, 0
		while i <= n do
			local at = string.find(src, inBraces and "[\"'`%[%-{}]" or "[\"'`%[%-]", i)
			if not at then
				table.insert(out, string.sub(src, i))
				i = n + 1
				break
			end
			if at > i then table.insert(out, string.sub(src, i, at - 1)) end
			local c = string.sub(src, at, at)
			if c == "-" then
				if string.sub(src, at, at + 1) == "--" then
					local eq = string.match(src, "^%[(=*)%[", at + 2)
					local stop
					if eq then
						local _, close = string.find(src, "]" .. eq .. "]", at + 4 + #eq, true)
						stop = close or n
					else
						stop = (string.find(src, "\n", at, true) or (n + 1)) - 1
					end
					table.insert(out, " ")
					i = stop + 1
				else
					table.insert(out, "-")
					i = at + 1
				end
			elseif c == "{" or c == "}" then
				if c == "}" and depth == 0 then return table.concat(out), at end
				depth += (c == "{") and 1 or -1
				table.insert(out, c)
				i = at + 1
			elseif c == "[" then
				local eq = string.match(src, "^%[(=*)%[", at)
				if eq then
					local _, close = string.find(src, "]" .. eq .. "]", at + #eq + 2, true)
					local stop = close or n
					if blank then
						table.insert(out, "[" .. eq .. "[]" .. eq .. "]")
					else
						table.insert(out, string.sub(src, at, stop))
					end
					i = stop + 1
				else
					table.insert(out, "[")
					i = at + 1
				end
			elseif c == "`" then
				table.insert(out, "`")
				local j = at + 1
				while j <= n do
					local d = string.sub(src, j, j)
					if d == "\\" then
						if not blank then table.insert(out, string.sub(src, j, j + 1)) end
						j += 2
					elseif d == "`" then
						break
					elseif d == "{" then
						local inner, close = run(j + 1, true)
						table.insert(out, "{" .. inner .. "}")
						j = close + 1
					else
						if not blank then table.insert(out, d) end
						j += 1
					end
				end
				table.insert(out, "`")
				i = j + 1
			else
				-- a quoted string: up to the same quote that is not escaped (or the end of the line)
				local j = at + 1
				while j <= n do
					local d = string.sub(src, j, j)
					if d == "\\" then
						j += 2
					elseif d == c or d == "\n" then
						break
					else
						j += 1
					end
				end
				if blank then
					table.insert(out, c .. c)
				else
					table.insert(out, string.sub(src, at, math.min(j, n)))
				end
				i = j + 1
			end
		end
		return table.concat(out), n + 1
	end
	return (run(1, false))
end

-- Strings joined with .. put together, so "Http".."Service", ("Http")..("Service") and [[Http]]..[[Service]] all
-- become HttpService. Every closing mark is tried against every opening mark.
local CLOSERS, OPENERS = { '"', "'" }, { '"', "'" }
for _, eq in ipairs({ "", "=", "==", "===" }) do
	table.insert(CLOSERS, "%]" .. eq .. "%]")
	table.insert(OPENERS, "%[" .. eq .. "%[")
end
local function joinStrings(src)
	if not string.find(src, "..", 1, true) then return src end
	for _, close in ipairs(CLOSERS) do
		for _, open in ipairs(OPENERS) do
			src = string.gsub(src, close .. "[%s%)]*%.%.[%s%(]*" .. open, "")
		end
	end
	return src
end

-- Comments out, strings joined, runs of spaces made one and spaces beside punctuation dropped.
local function tidy(src)
	local text = joinStrings(withoutComments(src))
	text = string.gsub(text, "%s+", " ")
	text = string.gsub(text, " ?([%(%),%.%+%-=;{}%[%]]) ?", "%1")
	return text
end

-- require used as a value (xpcall(require, ...), task.defer(require, ...), coroutine.wrap(require), local r = require)
-- rather than called straight away: it can then be run with an asset id the other patterns never see. Looked for in the
-- source with comments and the insides of strings taken out, and a name after a dot or colon (x.require) is not it.
local function requireAsValue(src)
	local text = string.gsub(withoutComments(src, true), "%s+", " ")
	local from = 1
	while true do
		local s, e = string.find(text, "%f[%w_]require%f[^%w_]", from)
		if not s then return false end
		from = e + 1
		local tail = string.sub(text, math.max(1, s - 32), s - 1)
		local before = string.match(tail, "(%S) *$")
		local beforeThat = string.match(tail, "(%S) *%S *$")
		local property = before == ":" or (before == "." and beforeThat ~= ".")
		-- a call: require(...), or Lua's call forms require "x", require [[x]], require {x} and require `x`
		if not property and not string.find(text, '^ *[%("\'%[{`]', e + 1) then return true end
	end
end

local function obfuscation(src, longest)
	local why = {}
	local _, escapes = string.gsub(src, "\\%d%d?%d?", "")
	local _, hexEscapes = string.gsub(src, "\\x%x%x", "")
	if escapes + hexEscapes > 40 then table.insert(why, (escapes + hexEscapes) .. " escaped characters in strings") end
	if string.find(src, HEX_RUN) then table.insert(why, "a long run of hex digits") end
	if string.find(src, "[Il1][Il1][Il1][Il1][Il1][Il1][Il1][Il1][Il1]") then table.insert(why, "look-alike names such as IlIl1lI") end
	local _, chars = string.gsub(src, "string%.char", "")
	if chars > 8 then table.insert(why, chars .. " string.char calls") end
	if longest > 2000 then table.insert(why, "a line " .. longest .. " characters long") end
	return why
end

local rank = { clean = 0, review = 1, dangerous = 2 }
local verdict, reasons, seenReason = "clean", {}, {}
local function raise(level, reason)
	if rank[level] > rank[verdict] then verdict = level end
	if not seenReason[reason] then
		seenReason[reason] = true
		table.insert(reasons, level .. ": " .. reason)
	end
end

local function relative(inst)
	local names, cur = {}, inst
	while cur and cur ~= root do
		table.insert(names, 1, cur.Name)
		cur = cur.Parent
	end
	table.insert(names, 1, root.Name)
	return table.concat(names, ".")
end

local all = root:GetDescendants()
table.insert(all, 1, root)
local byClass, scripts, links = {}, {}, {}
local parts, unreadable = 0, 0
for n, d in ipairs(all) do
	byClass[d.ClassName] = (byClass[d.ClassName] or 0) + 1
	if d:IsA("BasePart") then parts += 1 end
	if d:IsA("LuaSourceContainer") then
		local ok, src = pcall(function() return d.Source end)
		local item = { path = relative(d), class = d.ClassName, flags = {} }
		-- LinkedSource is asked before the source is read, so it is reported even when the source cannot be
		local okL, linked = pcall(function() return (d :: any).LinkedSource end)
		if okL and linked ~= nil and linked ~= "" then
			table.insert(item.flags, "LinkedSource: loads its code from an asset")
			raise("dangerous", "LinkedSource: loads its code from an asset (" .. item.path .. ")")
		end
		if not ok or type(src) ~= "string" then
			unreadable += 1
			item.lines = 0
			table.insert(item.flags, "source could not be read")
			raise("review", "a script's source could not be read (" .. item.path .. ")")
		else
			local lines, longest = 0, 0
			for line in string.gmatch(src .. "\n", "([^\n]*)\n") do
				lines += 1
				if #line > longest then longest = #line end
			end
			if string.sub(src, -1) == "\n" or src == "" then lines -= 1 end
			item.lines, item.longest_line = lines, longest
			local joined, tidied = joinStrings(src), tidy(src)
			for _, check in ipairs(CHECKS) do
				local hit = false
				local named = not check[4] or string.find(joined, check[4], 1, true) or string.find(tidied, check[4], 1, true)
				for _, pat in ipairs(named and check[3] or {}) do
					if string.find(src, pat) or string.find(joined, pat) or string.find(tidied, pat) then hit = true break end
				end
				if hit then
					table.insert(item.flags, check[1])
					raise(check[2], check[1] .. " (" .. item.path .. ")")
				end
			end
			if requireAsValue(src) then
				local text = "require handed over as a value, so it can be called later with an asset id"
				table.insert(item.flags, text)
				raise("dangerous", text .. " (" .. item.path .. ")")
			end
			local why = obfuscation(src, longest)
			if #why > 0 then
				local text = "likely obfuscated: " .. table.concat(why, ", ")
				table.insert(item.flags, text)
				raise("dangerous", text .. " (" .. item.path .. ")")
			elseif longest > 500 then
				table.insert(item.flags, "very long line (" .. longest .. " characters)")
				raise("review", "very long line (" .. item.path .. ")")
			end
		end
		-- where it sits
		local parent = d.Parent
		local odd
		if d ~= root and parent then
			for _, class in ipairs(ODD_PARENTS) do
				if parent:IsA(class) then odd = "inside a " .. parent.ClassName break end
			end
		end
		local depth, cur = 0, d
		while cur and cur ~= root do depth += 1 cur = cur.Parent end
		if not odd and depth >= 8 then odd = depth .. " levels deep" end
		if not odd and (SPOOF[d.Name] or string.match(d.Name, "^%s*$") or #d.Name > 60) then
			odd = "named \"" .. string.sub(d.Name, 1, 30) .. "\", like a different kind of object"
		end
		if odd then
			table.insert(item.flags, "unusual place: " .. odd)
			raise("review", "script in an unusual place: " .. odd .. " (" .. item.path .. ")")
		end
		local okE, enabled = pcall(function() return d.Enabled end)
		if okE and enabled == false then item.disabled = true end
		table.insert(scripts, item)
	end
	if d:IsA("PackageLink") then
		raise("review", "PackageLink: can pull in newer content from a published package (" .. relative(d) .. ")")
	end
	-- joints and constraints that hold on to something outside
	for _, prop in ipairs({ "Part0", "Part1", "Attachment0", "Attachment1" }) do
		local ok, other = pcall(function() return (d :: any)[prop] end)
		if ok and typeof(other) == "Instance" and other ~= root and not other:IsDescendantOf(root) then
			table.insert(links, { from = relative(d), class = d.ClassName, property = prop, to = other:GetFullName() })
		end
	end
	if n % 4000 == 0 then task.wait() end
end
if #links > 0 then raise("review", #links .. " weld(s) or constraint(s) attached to things outside the model") end

local classes = {}
for class, count in pairs(byClass) do table.insert(classes, { class = class, count = count }) end
table.sort(classes, function(a, b) if a.count == b.count then return a.class < b.class end return a.count > b.count end)
while #classes > 15 do table.remove(classes) end
local shown = {}
table.sort(scripts, function(a, b) if #a.flags == #b.flags then return a.path < b.path end return #a.flags > #b.flags end)
for i = 1, math.min(#scripts, 200) do shown[i] = scripts[i] end
for i = #links, 41, -1 do links[i] = nil end

return game:GetService("HttpService"):JSONEncode({
	target = root:GetFullName(), verdict = verdict, reasons = reasons,
	totals = { instances = #all, parts = parts, scripts = #scripts, scripts_unreadable = unreadable, top_classes = classes },
	scripts = shown, scripts_not_shown = #scripts - #shown, outside_links = links,
})
