{
  description = "PodStudio: AirPods and Beats on Linux";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  outputs =
    { self, nixpkgs }:
    let
      systems = [ "x86_64-linux" "aarch64-linux" ];
      each = f: nixpkgs.lib.genAttrs systems (system: f nixpkgs.legacyPackages.${system});
    in
    {
      packages = each (pkgs: rec {
        podstudio = pkgs.callPackage ./packaging/nix/package.nix { };
        default = podstudio;
      });

      overlays.default = final: _: {
        podstudio = final.callPackage ./packaging/nix/package.nix { };
      };
    };
}
