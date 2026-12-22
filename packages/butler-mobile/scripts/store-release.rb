#!/usr/bin/env ruby
# Check store state, upload test builds, or release them with check, upload, or release.
# BUTLER_RELEASE_CONFIG: folder with the store keys (asc/, play/, expo-token).
# BUTLER_IOS_GEMS: fastlane bundle (Gemfile, flbin/).

require "openssl"
require "json"
require "net/http"
require "base64"
require "open3"
require "fileutils"
require "tmpdir"
require "optparse"

def required_folder(name)
  value = ENV[name].to_s
  abort "#{name} is not set; see packages/butler-mobile/README.md" if value.empty?
  File.expand_path(value)
end

CONFIG = required_folder("BUTLER_RELEASE_CONFIG")
IOS_GEMS = required_folder("BUTLER_IOS_GEMS")
ASC_KEY_ID = "4QXWH89HM9"
ASC_APP_ID = "6837217542"
PACKAGE = "games.hexpy.butler"
EAS = "eas-cli@27.11.0"
MOBILE = File.expand_path("..", __dir__)
EDITABLE_STATES = %w[PREPARE_FOR_SUBMISSION DEVELOPER_REJECTED REJECTED].freeze
BUILD_FIELDS = "version,processingState,usesNonExemptEncryption"

module Asc
  ROOT = "https://api.appstoreconnect.apple.com"

  def self.token
    issuer = File.read("#{CONFIG}/asc/issuer-id").strip
    key = OpenSSL::PKey::EC.new(File.read("#{CONFIG}/asc/AuthKey_#{ASC_KEY_ID}.p8"))
    now = Time.now.to_i
    header = { alg: "ES256", kid: ASC_KEY_ID, typ: "JWT" }
    claims = { iss: issuer, iat: now, exp: now + 900, aud: "appstoreconnect-v1" }
    message = [header, claims].map { |part| Base64.urlsafe_encode64(JSON.dump(part), padding: false) }.join(".")
    der = key.sign(OpenSSL::Digest::SHA256.new, message)
    signature = OpenSSL::ASN1.decode(der).value.map { |part| part.value.to_s(2).rjust(32, "\x00") }.join
    "#{message}.#{Base64.urlsafe_encode64(signature, padding: false)}"
  end
end

def asc(method, path, body = nil)
  uri = URI("#{Asc::ROOT}#{path}")
  request = Net::HTTP.const_get(method.capitalize).new(uri)
  request["Authorization"] = "Bearer #{Asc.token}"
  request["Content-Type"] = "application/json"
  request.body = JSON.dump(body) if body
  response = Net::HTTP.start(uri.host, uri.port, use_ssl: true, max_retries: 0) do |http|
    http.request(request)
  end
  return response.body.to_s.empty? ? nil : JSON.parse(response.body) if response.is_a?(Net::HTTPSuccess)

  errors = JSON.parse(response.body.to_s)["errors"]
rescue JSON::ParserError
  raise "App Store Connect HTTP #{response.code}: invalid JSON"
else
  details = Array(errors).map { |error| error["detail"] }.compact
  raise (["App Store Connect HTTP #{response.code}"] + details).join("\n")
end

def asc_entries(path)
  entries = []
  while path
    page = asc("get", path)
    entries.concat(page.fetch("data"))
    next_url = page.dig("links", "next")
    path = next_url && URI(next_url).request_uri
  end
  entries
end

def fastlane(*args)
  env = {
    "PATH" => "#{IOS_GEMS}/flbin:#{ENV['PATH']}", "BUNDLE_GEMFILE" => "#{IOS_GEMS}/Gemfile",
    "LANG" => "en_US.UTF-8", "FASTLANE_SKIP_UPDATE_CHECK" => "1", "FASTLANE_HIDE_CHANGELOG" => "1"
  }
  output, status = Open3.capture2e(env, "fastlane", *args)
  return output if status.success?

  $stderr.puts output.lines.last(40)
  api_error = output.gsub(/\e\[[\d;]*m/, "").lines.grep(/Google Api Error:/).last
  raise(api_error&.strip || "fastlane #{args[1]} failed (#{status})")
end

def eas(*args)
  Dir.mktmpdir do |tmp|
    env = { "EXPO_TOKEN" => File.read("#{CONFIG}/expo-token").strip, "TMPDIR" => tmp }
    stdout, stderr, status = Open3.capture3(env, "bunx", EAS, *args, chdir: MOBILE)
    unless status.success?
      $stderr.puts (stdout.lines + stderr.lines).last(40)
      raise "eas #{args.first} failed (#{status})"
    end

    stdout
  end
end

def ios_build(version, build_number)
  query = URI.encode_www_form(
    "filter[app]" => ASC_APP_ID, "filter[version]" => build_number,
    "filter[preReleaseVersion.version]" => version, "fields[builds]" => BUILD_FIELDS
  )
  asc("get", "/v1/builds?#{query}").fetch("data").first
end

def play_codes(track)
  output = fastlane("run", "google_play_track_version_codes", "package_name:#{PACKAGE}",
                    "track:#{track}", "json_key:#{CONFIG}/play/butler-play.json")
  result = output[/Result: (\[[\d, ]*\])/, 1]
  raise "fastlane returned no version codes for #{track}" unless result

  JSON.parse(result)
end

def app_store_versions
  asc_entries("/v1/apps/#{ASC_APP_ID}/appStoreVersions")
end

def shippable_version(version)
  entry = app_store_versions.find { |item| item.dig("attributes", "versionString") == version }
  if entry && !EDITABLE_STATES.include?(entry.dig("attributes", "appStoreState"))
    raise "version #{version} is already on the App Store: bump packages/butler-mobile/app.json first"
  end
  entry
end

def check(version)
  puts "app.json version #{version}"
  app_store_versions.each do |entry|
    puts entry.fetch("attributes").values_at("versionString", "appStoreState").join(" ")
  end
  query = URI.encode_www_form("filter[app]" => ASC_APP_ID, "sort" => "-uploadedDate",
                              "limit" => 5, "fields[builds]" => BUILD_FIELDS)
  asc("get", "/v1/builds?#{query}").fetch("data").each do |entry|
    number, state, encryption = entry.fetch("attributes").values_at("version", "processingState", "usesNonExemptEncryption")
    puts "iOS build #{number} #{state} usesNonExemptEncryption=#{JSON.dump(encryption)}"
  end
  failed = false
  %w[internal production].each do |track|
    puts "Play #{track}: #{play_codes(track).inspect}"
  rescue RuntimeError => error
    puts "Play #{track}: #{error.message}"
    failed = true
  end
  exit 1 if failed
end

def poll(label, minutes, success, failures)
  deadline = Process.clock_gettime(Process::CLOCK_MONOTONIC) + minutes * 60
  loop do
    record, state = yield
    return record if state == success
    raise "#{label}: #{state}" if failures.include?(state)

    remaining = deadline - Process.clock_gettime(Process::CLOCK_MONOTONIC)
    raise "#{label} timed out after #{minutes} minutes" if remaining <= 0

    sleep [60, remaining].min
  end
end

def ipa_build_number(ipa)
  plist, _, unzip = Open3.capture3("unzip", "-p", ipa, "Payload/*.app/Info.plist", binmode: true)
  raise "Could not read Info.plist from IPA" unless unzip.success?

  number, _, plutil = Open3.capture3("plutil", "-extract", "CFBundleVersion", "raw", "-", stdin_data: plist)
  raise "Could not read CFBundleVersion from IPA" unless plutil.success? && !number.strip.empty?

  number.strip
end

def download(uri, path, redirects_left = 5)
  response = Net::HTTP.start(uri.host, uri.port, use_ssl: uri.scheme == "https", max_retries: 0) do |http|
    http.request(Net::HTTP::Get.new(uri)) do |response|
      case response
      when Net::HTTPSuccess
        File.open(path, "wb") { |file| response.read_body { |chunk| file.write(chunk) } }
      when Net::HTTPRedirection
        next
      else
        raise "Android artifact download HTTP #{response.code}"
      end
    end
  end
  return unless response.is_a?(Net::HTTPRedirection)
  raise "too many redirects" if redirects_left.zero?

  download(uri.merge(response.fetch("location")), path, redirects_left - 1)
end

def upload(version)
  status, git = Open3.capture2("git", "-C", MOBILE, "status", "--porcelain")
  raise "Could not check git status" unless git.success?
  raise "Upload requires a clean checkout" unless status.empty?

  shippable_version(version)
  android = JSON.parse(eas("build", "--platform", "android", "--profile", "production",
                           "--non-interactive", "--no-wait", "--json")).first
  android_id = android.fetch("id")
  Dir.mktmpdir do |tmp|
    ipa = "#{tmp}/butler.ipa"
    eas("build", "--local", "--platform", "ios", "--profile", "production", "--non-interactive", "--output", ipa)
    number = ipa_build_number(ipa)
    eas("submit", "-p", "ios", "--profile", "production", "--path", ipa, "--non-interactive")

    build = poll("iOS build #{number}", 90, "VALID", %w[INVALID FAILED]) do
      entry = ios_build(version, number)
      [entry, entry&.dig("attributes", "processingState")]
    end
    if build.dig("attributes", "usesNonExemptEncryption").nil?
      id = build.fetch("id")
      asc("patch", "/v1/builds/#{id}", data: { type: "builds", id: id, attributes: { usesNonExemptEncryption: false } })
    end

    finished = poll("Android build #{android_id}", 60, "FINISHED", %w[ERRORED CANCELED]) do
      entry = JSON.parse(eas("build:view", android_id, "--json"))
      [entry, entry.fetch("status")]
    end
    android_code = finished.fetch("appBuildVersion")
    aab = "#{tmp}/butler.aab"
    download(URI(finished.fetch("artifacts").fetch("buildUrl")), aab)
    fastlane("run", "upload_to_play_store", "package_name:#{PACKAGE}", "json_key:#{CONFIG}/play/butler-play.json",
             "aab:#{aab}", "track:internal", "release_status:completed", "skip_upload_metadata:true",
             "skip_upload_changelogs:true", "skip_upload_images:true", "skip_upload_screenshots:true")

    sha, git = Open3.capture2("git", "-C", MOBILE, "rev-parse", "--short", "HEAD")
    raise "Could not read commit SHA" unless git.success?

    puts "upload done: version #{version}, iOS build #{number} (TestFlight, encryption answered), Android versionCode #{android_code} (internal), commit #{sha.strip}"
  end
end

def submit_ios(version, number, notes)
  app = { data: { type: "apps", id: ASC_APP_ID } }
  entry = shippable_version(version) || asc("post", "/v1/appStoreVersions", data: {
    type: "appStoreVersions", attributes: { platform: "IOS", versionString: version, releaseType: "AFTER_APPROVAL" },
    relationships: { app: app }
  }).fetch("data")
  id = entry.fetch("id")
  localizations = asc_entries("/v1/appStoreVersions/#{id}/appStoreVersionLocalizations")
  localizations.each do |localization|
    locale = localization.dig("attributes", "locale")
    raise "Unsupported App Store locale #{locale}" unless locale == "ko" || locale.start_with?("en-")
  end
  localizations.each do |localization|
    locale = localization.dig("attributes", "locale")
    localization_id = localization.fetch("id")
    asc("patch", "/v1/appStoreVersionLocalizations/#{localization_id}", data: {
      type: "appStoreVersionLocalizations", id: localization_id, attributes: { whatsNew: notes.fetch(locale == "ko" ? "ko" : "en") }
    })
  end

  build = ios_build(version, number)
  raise "iOS build #{number} is not VALID" unless build&.dig("attributes", "processingState") == "VALID"

  asc("patch", "/v1/appStoreVersions/#{id}/relationships/build", data: { type: "builds", id: build.fetch("id") })
  submission = asc("post", "/v1/reviewSubmissions", data: {
    type: "reviewSubmissions", attributes: { platform: "IOS" }, relationships: { app: app }
  }).fetch("data")
  submission_id = submission.fetch("id")
  asc("post", "/v1/reviewSubmissionItems", data: {
    type: "reviewSubmissionItems", relationships: {
      reviewSubmission: { data: { type: "reviewSubmissions", id: submission_id } },
      appStoreVersion: { data: { type: "appStoreVersions", id: id } }
    }
  })
  asc("patch", "/v1/reviewSubmissions/#{submission_id}", data: {
    type: "reviewSubmissions", id: submission_id, attributes: { submitted: true }
  }).fetch("data").fetch("attributes").fetch("state")
end

def release(version, options)
  number, code, file = options.values_at(:ios_build, :android_code, :notes)
  raise "release requires --ios-build, --android-code and --notes" unless number && code && file

  notes = JSON.parse(File.read(file))
  %w[ko en].each do |language|
    value = notes.is_a?(Hash) && notes[language]
    raise "Release notes require #{language} text of at most 500 characters" unless value.is_a?(String) && value.length <= 500
  end
  raise "Android versionCode #{code} is not on internal" unless play_codes("internal").include?(code)

  state = submit_ios(version, number, notes)
  puts "iOS submission state: #{state}"

  Dir.mktmpdir do |tmp|
    metadata = "#{tmp}/metadata"
    { "ko-KR" => "ko", "en-US" => "en" }.each do |locale, language|
      dir = "#{metadata}/#{locale}/changelogs"
      FileUtils.mkdir_p(dir)
      File.write("#{dir}/#{code}.txt", notes.fetch(language))
    end
    fastlane("run", "upload_to_play_store", "package_name:#{PACKAGE}", "json_key:#{CONFIG}/play/butler-play.json",
             "track:internal", "track_promote_to:production", "version_code:#{code}", "rollout:1",
             "release_status:completed", "metadata_path:#{metadata}", "skip_upload_aab:true", "skip_upload_apk:true",
             "skip_upload_metadata:true", "skip_upload_images:true", "skip_upload_screenshots:true")
  end
  raise "Android versionCode #{code} is missing from production" unless play_codes("production").include?(code)

  puts "release done: iOS #{version} (#{number}) #{state}, Android #{code} production 100%"
end

begin
  command = ARGV.shift
  version = JSON.parse(File.read("#{MOBILE}/app.json")).fetch("expo").fetch("version")
  case command
  when "check", "upload"
    raise "Unexpected arguments for #{command}" unless ARGV.empty?

    command == "check" ? check(version) : upload(version)
  when "release"
    options = {}
    OptionParser.new do |parser|
      parser.on("--ios-build N") { |number| options[:ios_build] = number }
      parser.on("--android-code C", Integer) { |code| options[:android_code] = code }
      parser.on("--notes FILE") { |file| options[:notes] = file }
    end.parse!(ARGV)
    raise "Unexpected arguments for release" unless ARGV.empty?

    release(version, options)
  else
    abort "Usage: store-release.rb check | upload | release --ios-build N --android-code C --notes FILE"
  end
rescue JSON::ParserError
  abort "Invalid JSON"
rescue RuntimeError, SystemCallError, OptionParser::ParseError => error
  abort error.message
end
