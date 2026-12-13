{
  description = "hfl, a human-feedback labeling webapp";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-26.11";

  outputs =
    { self, nixpkgs }:
    let
      inherit (nixpkgs) lib;
      forSystems = systems: f: lib.genAttrs systems (system: f nixpkgs.legacyPackages.${system});
      linux = [
        "aarch64-linux"
        "x86_64-linux"
      ];
      all = linux ++ [
        "aarch64-darwin"
        "x86_64-darwin"
      ];
    in
    {
      packages = forSystems all (pkgs: {
        default = self.packages.${pkgs.stdenv.hostPlatform.system}.hfl;
        hfl = pkgs.callPackage ./package.nix { };
      });

      checks = forSystems linux (pkgs: {
        vm = import ./test/vm.nix { inherit self pkgs; };
      });

      devShells = forSystems all (pkgs: {
        default = pkgs.mkShell {
          inputsFrom = [ self.packages.${pkgs.stdenv.hostPlatform.system}.hfl ];
          packages = [
            pkgs.clippy
            pkgs.nodejs
            pkgs.rust-analyzer
            pkgs.rustfmt
          ];
        };
      });

      formatter = forSystems all (pkgs: pkgs.nixfmt-tree);

      nixosModules = {
        default = self.nixosModules.hfl;
        hfl = import ./module.nix { inherit self; };
      };
    };
}
