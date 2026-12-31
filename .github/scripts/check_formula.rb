# Run only from the synthetic fixture's temporary drafts directory via brew ruby.
require "json"

path = Pathname.pwd/"seatwise.rb"
selections = {}
[[:macos, :arm], [:macos, :intel], [:linux, :intel]].each do |os, arch|
  Homebrew::SimulateSystem.with(os: os, arch: arch) do
    formula = Formulary.from_contents("seatwise", path, path.read)
    raise "Missing formula test" unless formula.test_defined?

    platform = "#{os}-#{arch}"
    selections[platform] = {
      name: formula.name, version: formula.version.to_s, url: formula.stable.url,
      sha256: formula.stable.checksum.to_s, dependencies: formula.deps.map(&:name),
    }

    # Stage the unpacked fixture without fetching, linking or writing into Homebrew.
    dest = path.parent/platform
    [:bin, :doc, :pkgshare].each do |key|
      formula.define_singleton_method(key) { dest/key.to_s }
    end
    source = path.parent.parent/File.basename(formula.stable.url, ".tar.gz")
    Dir.chdir(source) { formula.install }
  end
end
puts JSON.generate(selections)
