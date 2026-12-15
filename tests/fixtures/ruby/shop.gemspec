Gem::Specification.new do |spec|
  spec.name = "shop"
  spec.version = "0.1.0"
  spec.required_ruby_version = ">= 3.1"
  spec.files = Dir["lib/**/*.rb"]
  spec.add_dependency "bigdecimal", "~> 3.1"
  spec.add_development_dependency "minitest"
end
