# Crane packages Git workspace crates separately. Rune's newly split text crate
# still includes font assets through a sibling path; make those includes local
# in the vendored build tree, without changing the pinned upstream checkout.
{ pkgs }:
packages: drv:
if pkgs.lib.any (package: package.name == "rune") packages then
  drv.overrideAttrs (old: {
    nativeBuildInputs = (old.nativeBuildInputs or []) ++ [ pkgs.python3 ];
    preInstall = (old.preInstall or "") + ''
      find vendor -name Cargo.toml.orig -type f -delete
      mkdir -p crates/rune-text/assets
      cp -r crates/rune/assets/. crates/rune-text/assets/
      python3 - <<'PY'
      import os
      import re
      from pathlib import Path
      assets = Path("crates/rune-text/assets").resolve()
      for path in Path("crates/rune-text/src").rglob("*.rs"):
          text = path.read_text()
          local = os.path.relpath(assets, path.parent.resolve()) + "/"
          updated = re.sub(r"(?:\.\./)+rune/assets/", local, text)
          if text != updated:
              path.write_text(updated)
      PY
    '';
  })
else drv
