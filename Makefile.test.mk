.PHONY: desktop

# Runs this checkout's build next to an installed `picbook`, sharing its state.
desktop:
	install -d ~/.local/share/applications
	sed -e 's|^Exec=picbook|Exec=$(CURDIR)/target/preview/picbook|' \
		-e 's|^Name=.*|& (preview)|' \
		assets/picbook.desktop > ~/.local/share/applications/picbook-preview.desktop
	install -Dm644 assets/picbook.svg ~/.local/share/icons/hicolor/scalable/apps/picbook.svg
