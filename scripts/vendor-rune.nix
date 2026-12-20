# Rune and the patched GPU crates now come from separate Git revisions.
# Only the GPU checkout has vendor/ and Cargo's reserved manifest backups.
{ pkgs }:
packages: drv:
if pkgs.lib.any (package: builtins.elem package.name [ "naga" "wgpu-hal" ]) packages then
  drv.overrideAttrs (old: {
    preInstall = (old.preInstall or "") + ''
      find vendor -name Cargo.toml.orig -type f -delete
    '';
  })
else drv
