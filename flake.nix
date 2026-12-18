{
  description = "md-serve: serve a directory of markdown files (with mermaid diagrams) as a browsable site";

  inputs = {
    nixpkgs = {
      url = "github:NixOS/nixpkgs/nixos-unstable";
    };
  };

  outputs = { self, nixpkgs }:
    let
      inherit (nixpkgs) lib;
      systems = [
        "x86_64-linux"
        "aarch64-linux"
        "x86_64-darwin"
        "aarch64-darwin"
      ];

      forAllSystems = f: lib.genAttrs systems (system: f nixpkgs.legacyPackages.${system});

      cargoToml = fromTOML (builtins.readFile ./Cargo.toml);

      # Shared by the NixOS and home-manager modules; only the install target differs.
      mkModule = packagesOption: { config, lib, pkgs, ... }:
        let cfg = config.programs.md-serve;
        in {
          options.programs.md-serve = {
            enable = lib.mkEnableOption "Serve markdown markdown + mermaid documentation on local http server";
          };

          config = lib.mkIf cfg.enable (lib.setAttrByPath packagesOption [
            self.packages.${pkgs.stdenv.hostPlatform.system}.default
          ]);
        };
    in {
      packages = forAllSystems (pkgs:
        let
          md-serve = pkgs.rustPlatform.buildRustPackage {
            pname = cargoToml.package.name;
            version = cargoToml.package.version;

            # Only what the build needs, so editing docs/devenv files doesn't trigger rebuilds.
            src = pkgs.lib.fileset.toSource {
              root = ./.;
              fileset = pkgs.lib.fileset.unions [ ./Cargo.toml ./Cargo.lock ./build.rs ./src ./assets ];
            };

            cargoLock.lockFile = ./Cargo.lock;

            # syntect -> onig_sys: link the system oniguruma instead of building the bundled copy.
            nativeBuildInputs = with pkgs; [
              pkg-config
            ];

            buildInputs = with pkgs; [
              oniguruma
            ];

            env = {
              RUSTONIG_SYSTEM_LIBONIG = true;
            }

            # Build info shown on every page and by `md-serve --version` (see build.rs).
            # A flake build has no .git, so pass what the flake knows about its source.
            # Flakes don't expose the branch name (`ref`) for github: sources, so it's
            # usually absent; the commit and its date identify the build instead.
            // pkgs.lib.optionalAttrs (self ? rev || self ? dirtyRev) {
              MD_SERVE_GIT_REV = self.shortRev or self.dirtyShortRev;
              MD_SERVE_GIT_DATE =
                let d = self.lastModifiedDate;
                in "${builtins.substring 0 4 d}-${builtins.substring 4 2 d}-${builtins.substring 6 2 d}";
            }
            // pkgs.lib.optionalAttrs (self.sourceInfo ? ref) {
              MD_SERVE_GIT_BRANCH = self.sourceInfo.ref;
            };

            meta = {
              description = cargoToml.package.description;
              homepage = cargoToml.package.repository;
              mainProgram = cargoToml.package.name;
              platforms = pkgs.lib.platforms.unix;
            };
          };
        in {
          inherit md-serve;
          default = md-serve;
        });

      apps = forAllSystems (pkgs: {
        default = {
          type = "app";
          program = pkgs.lib.getExe self.packages.${pkgs.stdenv.hostPlatform.system}.default;
        };
      });

#       overlays.default = final: _prev: {
#         md-serve = self.packages.${final.stdenv.hostPlatform.system}.default;
#       };

      nixosModules.default = mkModule [ "environment" "systemPackages" ];

      homeManagerModules.default = mkModule [ "home" "packages" ];
    };
}
