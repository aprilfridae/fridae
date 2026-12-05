-- Finish an imported model. Paste into execute_luau (Edit) and edit the config.
-- Scales it to the size the Blender manifest gives, welds it, sets the pivot at
-- the base, makes MeshParts double sided, and rests it on the surface below.
local CONFIG = {
	path = "Workspace.TestLamp",        -- the inserted model
	name = "TestLamp",                  -- final name
	sizeStuds = { 2.4, 5.4, 2.4 },      -- size_studs from the manifest (x, y up, z)
	position = Vector3.new(0, 50, 0),   -- above the spot; it is dropped onto the surface
	yaw = 0,                            -- degrees around the vertical axis
	anchored = true,
}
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

local CHS = game:GetService("ChangeHistoryService")
local rec = CHS:TryBeginRecording("Place " .. CONFIG.name)
-- Everything runs inside pcall so an error cancels the open undo recording instead of leaving it open.
local okRun, result = pcall(function()
local inst, missing = resolve(CONFIG.path)
if not inst then error("not found: " .. tostring(missing) .. " in " .. CONFIG.path) end
local model = inst
if not model:IsA("Model") then
	local wrap = Instance.new("Model")
	wrap.Parent = model.Parent
	model.Parent = wrap
	model = wrap
end
model.Name = CONFIG.name
local parts = {}
for _, d in ipairs(model:GetDescendants()) do
	if d:IsA("BasePart") then table.insert(parts, d) end
end
if #parts == 0 then error("the model has no parts (the asset may still be processing)") end
-- scale to the intended height
local _, size = model:GetBoundingBox()
local want = CONFIG.sizeStuds
local factor = want[2] / math.max(size.Y, 1e-4)
if math.abs(factor - 1) > 0.02 then model:ScaleTo(model:GetScale() * factor) end
for _, p in ipairs(parts) do
	p.Anchored = true
	if p:IsA("MeshPart") then p.DoubleSided = true end
end
-- the biggest part holds the others; set it first, because setting PrimaryPart resets the pivot
local primary = model.PrimaryPart or parts[1]
for _, p in ipairs(parts) do
	if p.Size.Magnitude > primary.Size.Magnitude then primary = p end
end
model.PrimaryPart = primary
-- pivot at the centre of the world-axis AABB base (works even when the model or PrimaryPart is rotated)
local cf = model:GetBoundingBox()
local minY = math.huge
for _, p in ipairs(parts) do
	local c, s = p.CFrame, p.Size
	local halfY = 0.5 * (math.abs(c.RightVector.Y) * s.X + math.abs(c.UpVector.Y) * s.Y + math.abs(c.LookVector.Y) * s.Z)
	local bottom = c.Position.Y - halfY
	if bottom < minY then minY = bottom end
end
-- with a PrimaryPart set Roblox ignores WorldPivot, so the base is set through the primary part's PivotOffset
local base = CFrame.new(cf.Position.X, minY, cf.Position.Z)
primary.PivotOffset = primary.CFrame:ToObjectSpace(base)
-- rest it on whatever is below the requested position
local params = RaycastParams.new()
params.FilterDescendantsInstances = { model }
params.FilterType = Enum.RaycastFilterType.Exclude
local hit = workspace:Raycast(CONFIG.position, Vector3.new(0, -2000, 0), params)
local ground = hit and hit.Position or CONFIG.position
model:PivotTo(CFrame.new(ground) * CFrame.Angles(0, math.rad(CONFIG.yaw), 0))
-- weld to the primary part so code can move it as one
for _, p in ipairs(parts) do
	if p ~= primary and not p:FindFirstChildWhichIsA("WeldConstraint") then
		local w = Instance.new("WeldConstraint")
		w.Part0, w.Part1 = primary, p
		w.Parent = p
	end
	p.Anchored = CONFIG.anchored
end
local _, final = model:GetBoundingBox()
return string.format("%s placed at (%.1f, %.1f, %.1f), size (%.2f, %.2f, %.2f), %d parts, scale factor %.3f, ground %s",
	model:GetFullName(), ground.X, ground.Y, ground.Z, final.X, final.Y, final.Z, #parts, factor, hit and hit.Instance:GetFullName() or "none found")
end)
if rec then CHS:FinishRecording(rec, okRun and Enum.FinishRecordingOperation.Commit or Enum.FinishRecordingOperation.Cancel) end
if not okRun then error(result, 0) end
return result
