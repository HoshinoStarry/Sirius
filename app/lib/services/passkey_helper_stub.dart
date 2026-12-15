class PasskeyHelper {
  static bool get isSupported => false;

  static Future<Map<String, dynamic>> create(Map<String, dynamic> options) {
    throw UnsupportedError('Passkeys are only supported on Web');
  }

  static Future<Map<String, dynamic>> get(Map<String, dynamic> options) {
    throw UnsupportedError('Passkeys are only supported on Web');
  }
}
