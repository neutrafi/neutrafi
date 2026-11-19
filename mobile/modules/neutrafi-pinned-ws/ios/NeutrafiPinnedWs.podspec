Pod::Spec.new do |s|
  s.name             = 'NeutrafiPinnedWs'
  s.version          = '0.1.0'
  s.summary          = 'Pinned TLS WebSocket and float32 microphone capture'
  s.description      = 'Native transport for the Neutrafi Remote Protocol v1. It verifies the leaf certificate SHA-256 pin and records 48 kHz mono float32 PCM.'
  s.homepage         = 'https://neutrafi.local'
  s.license          = { :type => 'MIT' }
  s.author           = 'Neutrafi'
  s.platforms        = { :ios => '15.1', :tvos => '15.1' }
  s.source           = { :git => '' }
  s.source_files     = '**/*.{h,m,swift}'
  s.frameworks       = 'AVFoundation', 'Security'
  s.dependency 'ExpoModulesCore'
end
