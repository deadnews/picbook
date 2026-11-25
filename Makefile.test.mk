.PHONY: desktop

# The entry runs this checkout's `make build` output instead of `picui` from PATH.
desktop:
	install -d ~/.local/share/applications
	sed 's|^Exec=picui|Exec=$(CURDIR)/target/preview/picui|' assets/picui.desktop \
		> ~/.local/share/applications/picui.desktop
	install -Dm644 assets/picui.svg ~/.local/share/icons/hicolor/scalable/apps/picui.svg
