{ pkgs, ... }:

let
  workdir = "${toString ./.}";
in
{
  env = {
    WORKDIR = "${workdir}";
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
