// SPDX-FileCopyrightText: Copyright 2026 Eden Emulator Project
// SPDX-License-Identifier: GPL-3.0-or-later

#include <limits>

#include "core/play_time_manager.h"
#include "ui_set_play_time_dialog.h"
#include "yuzu/set_play_time_dialog.h"
#ifdef EDEN_RUST_MEMORY_MANAGER
#include "yuzu/rust_play_time_ffi.h"
#endif

SetPlayTimeDialog::SetPlayTimeDialog(QWidget* parent, u64 current_play_time)
    : QDialog(parent), ui{std::make_unique<Ui::SetPlayTimeDialog>()} {
    ui->setupUi(this);

#ifdef EDEN_RUST_MEMORY_MANAGER
    u64 hours{};
    std::uint32_t minutes{};
    std::uint32_t seconds{};
    if (eden_rust_play_time_split(current_play_time, &hours, &minutes, &seconds) != 0) {
        const int hours_value = hours > static_cast<u64>(std::numeric_limits<int>::max())
                                    ? 0
                                    : static_cast<int>(hours);
        ui->hoursSpinBox->setValue(hours_value);
        ui->minutesSpinBox->setValue(static_cast<int>(minutes));
        ui->secondsSpinBox->setValue(static_cast<int>(seconds));
    }
#else
    ui->hoursSpinBox->setValue(
        QString::fromStdString(PlayTime::PlayTimeManager::GetPlayTimeHours(current_play_time))
            .toInt());
    ui->minutesSpinBox->setValue(
        QString::fromStdString(PlayTime::PlayTimeManager::GetPlayTimeMinutes(current_play_time))
            .toInt());
    ui->secondsSpinBox->setValue(
        QString::fromStdString(PlayTime::PlayTimeManager::GetPlayTimeSeconds(current_play_time))
            .toInt());
#endif

    connect(ui->hoursSpinBox, QOverload<int>::of(&QSpinBox::valueChanged), this,
            &SetPlayTimeDialog::OnValueChanged);
    connect(ui->minutesSpinBox, QOverload<int>::of(&QSpinBox::valueChanged), this,
            &SetPlayTimeDialog::OnValueChanged);
    connect(ui->secondsSpinBox, QOverload<int>::of(&QSpinBox::valueChanged), this,
            &SetPlayTimeDialog::OnValueChanged);
}

SetPlayTimeDialog::~SetPlayTimeDialog() = default;

u64 SetPlayTimeDialog::GetTotalSeconds() const {
#ifdef EDEN_RUST_MEMORY_MANAGER
    u64 total_seconds{};
    const auto hours = static_cast<std::uint32_t>(ui->hoursSpinBox->value());
    const auto minutes = static_cast<std::uint32_t>(ui->minutesSpinBox->value());
    const auto seconds = static_cast<std::uint32_t>(ui->secondsSpinBox->value());
    if (eden_rust_play_time_total_seconds(hours, minutes, seconds, &total_seconds) == 0) {
        return 0;
    }
    return total_seconds;
#else
    const u64 hours = static_cast<u64>(ui->hoursSpinBox->value());
    const u64 minutes = static_cast<u64>(ui->minutesSpinBox->value());
    const u64 seconds = static_cast<u64>(ui->secondsSpinBox->value());

    return hours * 3600 + minutes * 60 + seconds;
#endif
}

void SetPlayTimeDialog::OnValueChanged() {
    if (ui->errorLabel->isVisible()) {
        ui->errorLabel->setVisible(false);
    }

    const u64 total_seconds = GetTotalSeconds();
#ifdef EDEN_RUST_MEMORY_MANAGER
    if (eden_rust_play_time_is_valid(total_seconds) == 0) {
#else
    constexpr u64 max_reasonable_time = 9999ULL * 3600;
    if (total_seconds > max_reasonable_time) {
#endif
        ui->errorLabel->setText(tr("Total play time reached maximum."));
        ui->errorLabel->setVisible(true);
    }
}
