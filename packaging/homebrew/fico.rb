# Written by the release workflow of https://github.com/fico-dev/cli, from
# its packaging/homebrew/fico.rb, and replaced with each stable release.
class Fico < Formula
  desc "Official CLI for the FICO® platform"
  homepage "https://github.com/fico-dev/cli"
  version "@VERSION@"
  license "Apache-2.0"

  # There is no build for Intel Macs.
  on_macos do
    on_arm do
      url "https://github.com/fico-dev/cli/releases/download/v@VERSION@/fico-@VERSION@-darwin-arm64.tar.gz"
      sha256 "@DARWIN_ARM64_SHA256@"
    end
  end

  # The static musl builds, which need no particular glibc.
  on_linux do
    on_intel do
      url "https://github.com/fico-dev/cli/releases/download/v@VERSION@/fico-@VERSION@-linux-amd64-musl.tar.gz"
      sha256 "@LINUX_AMD64_SHA256@"
    end

    on_arm do
      url "https://github.com/fico-dev/cli/releases/download/v@VERSION@/fico-@VERSION@-linux-arm64-musl.tar.gz"
      sha256 "@LINUX_ARM64_SHA256@"
    end
  end

  # The completions for bash, zsh and fish, which `fico completion generate
  # <shell>` prints.
  def install
    bin.install "fico"
    generate_completions_from_executable(bin/"fico", "completion", "generate")
  end

  test do
    assert_match "\"version\": \"#{version}\"", shell_output("#{bin}/fico version")
  end
end
