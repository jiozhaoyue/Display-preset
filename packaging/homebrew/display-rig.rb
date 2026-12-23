class DisplayRig < Formula
  desc "Native cross-platform touchscreen-to-display binding, screen rotation & display preset manager"
  homepage "https://github.com/jiozhaoyue/Display-preset"
  version "0.3.1"
  license "MIT"

  on_macos do
    on_arm do
      url "https://github.com/jiozhaoyue/Display-preset/releases/download/v0.3.1/DisplayRig-v0.3.1-macos-aarch64.tar.gz"
    end
  end

  on_linux do
    on_intel do
      url "https://github.com/jiozhaoyue/Display-preset/releases/download/v0.3.1/DisplayRig-v0.3.1-linux-x86_64.tar.gz"
    end
  end

  def install
    bin.install "display-rig"
  end

  test do
    assert_match "display-rig", shell_output("#{bin}/display-rig --version")
  end
end
