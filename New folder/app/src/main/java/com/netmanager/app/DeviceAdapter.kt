package com.netmanager.app

import android.view.LayoutInflater
import android.view.View
import android.view.ViewGroup
import android.widget.TextView
import androidx.core.content.ContextCompat
import androidx.recyclerview.widget.RecyclerView
import com.google.android.material.button.MaterialButton

class DeviceAdapter(
    private val onToggleBlock: (NetworkDevice) -> Unit,
    private val onConfigureSpeed: (NetworkDevice) -> Unit
) : RecyclerView.Adapter<DeviceAdapter.DeviceViewHolder>() {

    private val items = mutableListOf<NetworkDevice>()

    fun submitList(newItems: List<NetworkDevice>) {
        items.clear()
        items.addAll(newItems)
        notifyDataSetChanged()
    }

    override fun onCreateViewHolder(parent: ViewGroup, viewType: Int): DeviceViewHolder {
        val view = LayoutInflater.from(parent.context)
            .inflate(R.layout.item_device, parent, false)
        return DeviceViewHolder(view)
    }

    override fun onBindViewHolder(holder: DeviceViewHolder, position: Int) {
        holder.bind(items[position])
    }

    override fun getItemCount(): Int = items.size

    inner class DeviceViewHolder(itemView: View) : RecyclerView.ViewHolder(itemView) {
        private val tvName: TextView = itemView.findViewById(R.id.tvDeviceName)
        private val tvIpMac: TextView = itemView.findViewById(R.id.tvDeviceIpMac)
        private val tvStatus: TextView = itemView.findViewById(R.id.tvDeviceStatus)
        private val btnBlock: MaterialButton = itemView.findViewById(R.id.btnBlockToggle)
        private val btnSpeed: MaterialButton = itemView.findViewById(R.id.btnSpeedLimit)

        fun bind(device: NetworkDevice) {
            val ctx = itemView.context
            tvName.text = device.hostname
            tvIpMac.text = "IP: ${device.ip}  |  MAC: ${device.mac}"
            tvStatus.text = device.statusText

            val statusColor = when {
                device.isBlocked -> ContextCompat.getColor(ctx, R.color.danger)
                device.downloadLimitKbps > 0 || device.uploadLimitKbps > 0 ->
                    ContextCompat.getColor(ctx, R.color.warning)
                else -> ContextCompat.getColor(ctx, R.color.success)
            }
            tvStatus.setTextColor(statusColor)

            if (device.isBlocked) {
                btnBlock.text = "إلغاء الحظر"
                btnBlock.setTextColor(ContextCompat.getColor(ctx, R.color.success))
            } else {
                btnBlock.text = "فصل الشبكة"
                btnBlock.setTextColor(ContextCompat.getColor(ctx, R.color.danger))
            }

            btnBlock.setOnClickListener { onToggleBlock(device) }
            btnSpeed.setOnClickListener { onConfigureSpeed(device) }
        }
    }
}
