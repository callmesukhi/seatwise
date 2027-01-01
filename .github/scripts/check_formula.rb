# Run via brew ruby only from a disposable Seatwise test directory.
require "json"

def stage(formula, source, dest)
  raise "Missing formula test" unless formula.test_defined?

  # Don't fetch, link or write into Homebrew.
  [:bin, :doc, :pkgshare].each do |key|
    formula.define_singleton_method(key) { dest/key.to_s }
  end
  Dir.chdir(source) { formula.install }
end

path = Pathname.pwd/"seatwise.rb"
if ARGV == ["native"]
  formula = Formulary.from_contents("seatwise", path, path.read)
  stage(formula, path.parent/"source", path.parent/"native")
  ENV["HOMEBREW_TEST_PATH"] = (path.parent/"test home").tap(&:mkpath).to_s
  formula.run_test
  exit
end

raise "Unexpected formula rehearsal arguments" unless ARGV.empty?
selections = {}
[[:macos, :arm], [:macos, :intel], [:linux, :intel]].each do |os, arch|
  Homebrew::SimulateSystem.with(os: os, arch: arch) do
    formula = Formulary.from_contents("seatwise", path, path.read)
    platform = "#{os}-#{arch}"
    selections[platform] = {
      name: formula.name, version: formula.version.to_s, url: formula.stable.url,
      sha256: formula.stable.checksum.to_s, dependencies: formula.deps.map(&:name),
    }

    source = path.parent.parent/File.basename(formula.stable.url, ".tar.gz")
    stage(formula, source, path.parent/platform)
  end
end
puts JSON.generate(selections)
