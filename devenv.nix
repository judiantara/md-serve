{ pkgs, ... }:

let
  workdir = "${toString ./.}";
in
{
  env = {
    WORKDIR = "${workdir}";
    # syntect -> onig_sys: link the system Oniguruma (found via pkg-config) instead of
    # compiling the bundled copy. Same setting as the flake package build.
    RUSTONIG_SYSTEM_LIBONIG = "1";
  };

  enterShell = ''
  '';

  packages = with pkgs; [
    curl
    coreutils
    gnugrep
    tailwindcss_4
    tailwindcss-language-server
    mermaid-cli
    gnumake
    python3
    perl
    # Oniguruma regex library for syntect (onig_sys), located through pkg-config
    pkg-config
    oniguruma
  ];

  languages.rust = {
    enable = true;
    channel = "stable";
    components = [
      "rustc"
      "cargo"
      "clippy"
      "rustfmt"
      "rust-analyzer"
      "rust-src"
    ];
  };
}
