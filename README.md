# Azure Confidential VM Launcher (Rust)

A robust Rust CLI tool to provision **Azure Confidential VMs (AMD SEV-SNP)** with strict security requirements.

It specifically handles the creation of **DCasv5** series VMs with **`VMGuestStateOnly`** disk encryption.

## License

`SPDX-License-Identifier: MIT`

## Features

* **Confidential Compute:** Provisions `Standard_DC2as_v5` instances (AMD SEV-SNP).
* **High Security:** Enforces **Secure Boot**, **vTPM**, and **VMGuestStateOnly** OS disk encryption.
* **Networking:** Automatically sets up a VNet, Subnet, Standard Public IP, and **Network Security Group (NSG)** allowing SSH (Port 22).
* **Resiliency:** Implements an **Automatic Rollback Stack**. If any step fails (e.g., VM provisioning), it recursively deletes created resources (NIC -> IP -> VNet) to prevent "zombie" resources.
* **User Data:** Supports injecting custom user data (cloud-init/ignition) via environment variables.

## Prerequisites

1.  **Azure Subscription:** You must have quota for `DCasv5` series VMs in your target region.
2.  **Rust Toolchain:** [Install Rust](https://www.rust-lang.org/tools/install) (1.70+ recommended).
3.  **Azure CLI:** Installed and authenticated (`az login`).

## Configuration

The tool is configured entirely via environment variables. A helper script `setup_env.sh` is recommended.

### Environment Variables

| Variable | Description | Example |
| :--- | :--- | :--- |
| `AZURE_SUBSCRIPTION_ID` | Your Azure Subscription UUID. | `00000000-0000-0000-0000-000000000000` |
| `AZURE_RESOURCE_GROUP` | Name of the Resource Group (created if missing). | `my-confidential-rg` |
| `AZURE_VM_NAME` | Name of the VM and prefix for network resources. | `cvm-rust-01` |
| `AZURE_LOCATION` | Azure Region (must support DCasv5). | `eastus` |
| `AZURE_ZONE` | (Optional) Availability Zone. Recommended for CVMs. | `1` |
| `AZURE_ADMIN_USERNAME` | SSH Admin Username. | `azureuser` |
| `AZURE_VM_IMAGE` | The Image URN or Resource ID. | `Canonical:0001-com-ubuntu-confidential-vm-jammy:22_04-lts-cvm:latest` |
| `AZURE_SSH_KEY` | (Optional) Path or content of Public Key. Defaults to `~/.ssh/id_rsa.pub`. | |
| `AZURE_USER_DATA` | (Optional) Path to a cloud-init or ignition file. | `./cloud-init.yaml` |

### Recommended Images (Tested)
For Confidential VM features to work, you must use a Gen2 image that supports SEV-SNP:

* **Ubuntu 22.04 CVM:** `Canonical:0001-com-ubuntu-confidential-vm-jammy:22_04-lts-cvm:latest`
* **RHEL 9 Gen2:** `RedHat:RHEL:9-lvm-gen2:latest`

## Installation

```bash
# Build the project
cargo build --release
```

## Assisted-by: Gemini
