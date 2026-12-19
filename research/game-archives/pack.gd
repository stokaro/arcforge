# Run by a Godot engine: OUT=file.pck IN=fixtures/inputs [KEY=64 hex digits] \
#   godot --headless --script pack.gd   (godot3-server for Godot 3)
extends SceneTree
func _init():
	var out = OS.get_environment("OUT")
	var base = OS.get_environment("IN")
	var key = OS.get_environment("KEY")
	var p = PCKPacker.new()
	if key == "":
		print("start ", p.pck_start(out, 32))
	else:
		print("start ", p.pck_start(out, 32, key, true))
	for f in ["art/pixels.tga", "data/big.bin", "sound/tone.wav", "text/readme.txt"]:
		if key == "":
			print(f, " ", p.add_file("res://" + f, base + "/" + f))
		else:
			print(f, " ", p.add_file("res://" + f, base + "/" + f, true))
	print("flush ", p.flush(false))
	quit()
