# Terraform providers used by crates/deploy, pinned by version and checksum so
# nix caches them like any other fixed-output fetch. Update with
# `curl https://registry.terraform.io/v1/providers/hashicorp/google/<v>/download/<os>/<arch>`
# (the registry prints the download_url and shasum for each platform).
{ pkgs }:
let
  google = rec {
    version = "8.12.0";
    url =
      os: arch:
      "https://releases.hashicorp.com/terraform-provider-google/${version}/terraform-provider-google_${version}_${os}_${arch}.zip";
    shas = {
      "x86_64-linux" = {
        os = "linux";
        arch = "amd64";
        sha256 = "eddf30f53a99381388ff25702ed0c727586deb8c502cd5af395dc98afb217a49";
      };
      "aarch64-linux" = {
        os = "linux";
        arch = "arm64";
        sha256 = "2a6d9c60699366894da043e604ebe5fee9246bb01bef73ebd100d3dbaf3e5e34";
      };
      "aarch64-darwin" = {
        os = "darwin";
        arch = "arm64";
        sha256 = "84a44faf0dc811e48a8590e244c02ffff4a6a10095a4bc869979e7b0e94ae46d";
      };
      "x86_64-darwin" = {
        os = "darwin";
        arch = "amd64";
        sha256 = "f79b40a9d29763535baed6de1cd0d42960059916a1723f8fb4af8a2801dd2f4c";
      };
    };
  };
  plat =
    google.shas.${pkgs.stdenv.hostPlatform.system}
      or (throw "no terraform-provider-google build pinned for ${pkgs.stdenv.hostPlatform.system}");
  zip = pkgs.fetchurl {
    url = google.url plat.os plat.arch;
    sha256 = plat.sha256;
  };
in
pkgs.runCommand "horei-terraform-providers"
  {
    nativeBuildInputs = [ pkgs.unzip ];
    passthru.googleVersion = google.version;
  }
  ''
    mkdir -p $out
    unzip -q ${zip} -d $out/tmp
    mv $out/tmp/terraform-provider-google_v${google.version}* $out/google
    rm -r $out/tmp
    chmod +x $out/google
  ''
