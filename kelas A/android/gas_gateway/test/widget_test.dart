import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:gas_gateway/main.dart';

void main() {
  testWidgets('Reveals the feature input and live accuracy boundary', (
    tester,
  ) async {
    await tester.pumpWidget(const GasApp());
    expect(find.text('MONITORING GAS'), findsOneWidget);
    expect(find.text('CUPLIKAN UCI D1'), findsOneWidget);
    await tester.tap(find.text('Sensor fisik'));
    await tester.pumpAndSettle();
    expect(
      find.widgetWithText(TextField, '416 fitur dari akuisisi sensor'),
      findsOneWidget,
    );
    expect(find.textContaining('tidak mengukur akurasi'), findsOneWidget);
  });
}
