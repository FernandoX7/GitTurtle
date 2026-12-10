cask "gitturtle" do
  version "0.1.5,3e5c0be49198"
  sha256 "5fff8a82ed029aa9d273d162f50bb3ab3d320a2dc929901a4f2d0a5ea81108c3"

  url "https://github.com/FernandoX7/GitTurtle/releases/download/v#{version.csv.first}/GitTurtle-#{version.csv.first}-aarch64-apple-darwin-#{version.csv.second}-notarized.dmg"
  name "GitTurtle"
  desc "Native Git client for history inspection and everyday Git work"
  homepage "https://gitturtle.com/"

  livecheck do
    url "https://gitturtle.com/updates/macos/appcast.xml"
    regex(/GitTurtle-(\d+(?:\.\d+)+)-aarch64-apple-darwin-([0-9a-f]{12})-notarized\.zip/i)
    strategy :sparkle do |item, regex|
      match = item.url&.match(regex)
      next if match.blank?

      "#{match[1]},#{match[2]}"
    end
  end

  auto_updates true
  depends_on arch: :arm64
  depends_on macos: :monterey

  app "GitTurtle.app"

  zap trash: [
    "~/Library/Application Support/GitTurtle",
    "~/Library/Caches/com.gitturtle.GitTurtle",
    "~/Library/HTTPStorages/com.gitturtle.GitTurtle",
    "~/Library/Preferences/com.gitturtle.GitTurtle.plist",
    "~/Library/Saved Application State/com.gitturtle.GitTurtle.savedState",
    "~/Library/WebKit/com.gitturtle.GitTurtle",
  ]
end
