import 'dart:convert';
import 'dart:io';
import 'dart:typed_data';

import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:arcanum/app/vault_controller.dart';
import 'package:arcanum/browser/bridge_clients.dart';
import 'package:arcanum/browser/bridge_handler.dart';
import 'package:arcanum/browser/bridge_server.dart';
import 'package:arcanum/ui/app.dart';

import 'fake_tools.dart';
import 'fakes.dart';
import 'window.dart';

void main() {
  late VaultController controller;
  late MemoryBridgeClientStore store;
  late BridgeServer server;

  setUpAll(() => HttpOverrides.global = null);

  Future<void> setUpApp(WidgetTester tester) async {
    controller = VaultController(
      handle: FakeVaultHandle(),
      secretKeys: MemorySecretKeyStore(),
      quickUnlock: FakeQuickUnlockStore(available: false),
    );
    store = MemoryBridgeClientStore()
      ..saved = [
        PairedBrowser(
          id: 'b1',
          name: 'Opera',
          key: Uint8List(32),
          created: DateTime(2026, 11, 1),
        ),
      ];
    server = BridgeServer(
      handler: BridgeHandler(
        controller: controller,
        tools: FakeTools(),
        showApp: () async {},
      ),
      crypto: FakeBridgeCrypto(),
      store: store,
      ports: const [0],
    );
    await tester.runAsync(() async {
      await controller.create('master-password');
      controller.confirmEmergencyKit();
      await server.start();
    });
    useNarrowWindow(tester);
    await tester.pumpWidget(ArcanumApp(controller: controller, bridge: server));
    await tester.tap(find.byTooltip('Impostazioni'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Browser collegati'));
    await tester.pumpAndSettle();
  }

  // Disposing inside the test body cancels the auto-lock timer before the
  // binding checks for pending timers.
  Future<void> finish(WidgetTester tester) async {
    await tester.runAsync(server.stop);
    controller.dispose();
  }

  Future<void> pairStart(WidgetTester tester) => tester.runAsync(() async {
    final client = HttpClient();
    Future<Map<String, Object?>> post(Map<String, Object?> body) async {
      final req = await client.post('127.0.0.1', server.port!, '/v1');
      req.write(jsonEncode(body));
      final res = await req.close();
      return (jsonDecode(await utf8.decodeStream(res)) as Map)
          .cast<String, Object?>();
    }

    // Commit, then reveal (FakeBridgeCrypto: commitment == nonce).
    final nonce = base64.encode(List.filled(32, 5));
    final start = await post({
      'type': 'pair_start',
      'name': 'Chrome',
      'commit': nonce,
      'ek': base64.encode(List.filled(FakeBridgeCrypto.ekLength, 6)),
    });
    await post({
      'type': 'pair_reveal',
      'pairing': start['pairing'],
      'pub': base64.encode(List.filled(32, 3)),
      'nonce': nonce,
    });
    client.close();
  });

  testWidgets('settings entry opens the browsers screen with the list', (
    tester,
  ) async {
    await setUpApp(tester);
    expect(find.text('Collega browser'), findsOneWidget);
    expect(find.text('Opera'), findsOneWidget);

    await finish(tester);
  });

  testWidgets('a pending pairing shows the code and can be approved', (
    tester,
  ) async {
    await setUpApp(tester);
    await tester.tap(find.text('Collega browser'));
    // The waiting spinner never settles: pump frames instead.
    await tester.pump();
    await pairStart(tester);
    await tester.pumpAndSettle();

    expect(find.text('Collegare Chrome?'), findsOneWidget);
    // The app never shows the code: the user types the browser's.
    expect(find.text('123456'), findsNothing);
    await tester.enterText(find.byType(TextField), '000000');
    await tester.tap(find.widgetWithText(FilledButton, 'Collega'));
    await tester.runAsync(() => Future<void>.delayed(Duration.zero));
    await tester.pumpAndSettle();
    expect(find.text('Codice errato'), findsOneWidget);
    expect(store.saved.single.name, 'Opera');

    await tester.enterText(find.byType(TextField), '123456');
    await tester.tap(find.widgetWithText(FilledButton, 'Collega'));
    await tester.runAsync(() => Future<void>.delayed(Duration.zero));
    await tester.pumpAndSettle();

    expect(find.text('Collegare Chrome?'), findsNothing);
    expect(find.text('Chrome'), findsOneWidget);
    expect(store.saved.map((b) => b.name), ['Opera', 'Chrome']);

    await finish(tester);
  });

  testWidgets('a pending pairing can be rejected', (tester) async {
    await setUpApp(tester);
    await tester.tap(find.text('Collega browser'));
    // The waiting spinner never settles: pump frames instead.
    await tester.pump();
    await pairStart(tester);
    await tester.pumpAndSettle();
    await tester.tap(find.text('Rifiuta'));
    await tester.pumpAndSettle();
    expect(find.text('Collegare Chrome?'), findsNothing);
    expect(store.saved.single.name, 'Opera');

    await finish(tester);
  });

  testWidgets('revoke removes the browser', (tester) async {
    await setUpApp(tester);
    await tester.tap(find.text('Revoca'));
    await tester.runAsync(() => Future<void>.delayed(Duration.zero));
    await tester.pumpAndSettle();
    expect(find.text('Opera'), findsNothing);
    expect(store.saved, isEmpty);

    await finish(tester);
  });

  testWidgets('no settings entry without a bridge', (tester) async {
    controller = VaultController(
      handle: FakeVaultHandle(),
      secretKeys: MemorySecretKeyStore(),
      quickUnlock: FakeQuickUnlockStore(available: false),
    );
    await tester.runAsync(() async {
      await controller.create('master-password');
      controller.confirmEmergencyKit();
    });
    useNarrowWindow(tester);
    await tester.pumpWidget(ArcanumApp(controller: controller));
    await tester.tap(find.byTooltip('Impostazioni'));
    await tester.pumpAndSettle();
    expect(find.text('Browser collegati'), findsNothing);
    controller.dispose();
  });
}
