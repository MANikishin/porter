# Template of the formula published in the tap MANikishin/homebrew-porter
# (`brew install manikishin/porter/porter`). Do not publish it as it is:
# `packaging/homebrew/render-formula.sh <version> <SHA256SUMS>` fills the
# version and the SHA-256 of each archive from the release.
#
# It installs the prebuilt release archives: no Rust or Node build.
class Porter < Formula
  desc "Local manager of ports and dev services: a port registry, a daemon and a web panel"
  homepage "https://github.com/MANikishin/porter"
  license "MIT"

  on_macos do
    on_arm do
      url "https://github.com/MANikishin/porter/releases/download/v@VERSION@/porter-@VERSION@-aarch64-apple-darwin.tar.gz"
      sha256 "@SHA256:aarch64-apple-darwin@"
    end
    on_intel do
      url "https://github.com/MANikishin/porter/releases/download/v@VERSION@/porter-@VERSION@-x86_64-apple-darwin.tar.gz"
      sha256 "@SHA256:x86_64-apple-darwin@"
    end
  end

  on_linux do
    on_arm do
      url "https://github.com/MANikishin/porter/releases/download/v@VERSION@/porter-@VERSION@-aarch64-unknown-linux-musl.tar.gz"
      sha256 "@SHA256:aarch64-unknown-linux-musl@"
    end
    on_intel do
      url "https://github.com/MANikishin/porter/releases/download/v@VERSION@/porter-@VERSION@-x86_64-unknown-linux-musl.tar.gz"
      sha256 "@SHA256:x86_64-unknown-linux-musl@"
    end
  end

  def install
    bin.install "porter"
  end

  def caveats
    <<~EOS
      To start the Porter daemon at login, run once:
        porter daemon install
      The service runs #{opt_bin}/porter, which `brew upgrade` keeps current.
      After an upgrade, run `porter daemon install --keep-env` to restart
      the daemon on the new version with the overrides it had.
    EOS
  end

  test do
    assert_match version.to_s, shell_output("#{bin}/porter --version")
  end
end
