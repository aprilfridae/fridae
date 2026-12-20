# Writing Fridae plugins

1. Read README.md and the three files in starter/. Use the current SDK in sdk/index.ts and sdk/backend.rs. Work in a development checkout.
2. Run `python3 plugin.py new my-plugin` from this directory. Use a fresh, lower-case ID. Edit the generated plugin.json, index.ts and backend.rs together. Leave other plugins alone.
3. Register the UI through definePlugin. Use group, row, toggle, action, command and panel. Keep layouts in the SDK so the host supplies real Fridae controls. Only request capabilities and jobs that have a reviewed host implementation.
4. Match command names on both sides. Validate all inputs. Store local JSON through ctx.get and ctx.put. Avoid secrets and blocking work. Test a disabled command and a failed write. Keep data when a plugin is removed.
5. Run `python3 plugin.py build` and `python3 plugin.py check`. Include the three generated files with the source. Never edit a generated registry by hand.
6. Run the app checks in README.md, rebuild and verify on an isolated profile. The standalone repository needs the matching host source to run the plugin. Document any new host adapter and test each platform it affects.
